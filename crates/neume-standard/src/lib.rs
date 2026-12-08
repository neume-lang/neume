//! Standard package assembly for Neume applications.
//!
//! `neume-dsl` deliberately has no knowledge of particular musical
//! traditions. This crate selects the six packages shipped by the repository,
//! installs their existing realization adapters into `neume-app`'s single
//! root type, and exposes one process-wide immutable assembly.

#![doc(html_root_url = "https://docs.rs/neume-standard/0.1.0")]

mod midi_provider;

use std::sync::{Arc, OnceLock};

use neume_app::{ApplicationCompositionRoot, BundledPackage};
use neume_core::ticks::{Meter, PPQ};
use neume_core::{HarmonicContext, MidiEvent, Pattern, Ticks};
use neume_cyclic::{
    CYCLIC_PACKAGE_ID, CYCLIC_PACKAGE_VERSION, CYCLIC_PLAN_SORT, CyclicPackageError,
    CyclicPackagePlan, cyclic_context_with_capacity, cyclic_package_definition,
    decode_cyclic_package_plan, realize_in_context as realize_cyclic_in_context,
};
use neume_dsl::{
    CoreForm, DslType, ExpandedProgram, NamedMaterialization, NamedMaterializationSegment, Program,
    Schedule, ScheduleError, TracedSchedule,
};
use neume_genres::{
    COUNTERPOINT_PACKAGE_ID, COUNTERPOINT_PACKAGE_VERSION, COUNTERPOINT_PLAN_SORT,
    CounterpointHarmony, CounterpointMaterializer, CounterpointPackageError, CounterpointPlan,
    counterpoint_package_definition, decode_counterpoint_plan,
};
use neume_modal::{
    MODAL_PACKAGE_ID, MODAL_PACKAGE_VERSION, MODAL_REALIZATION_PLAN_SORT, ModalMidiEvent,
    ModalPackageError, ModalRealizationPlan, decode_modal_realization_plan,
    modal_package_definition,
};
use neume_package::{PackageReviewError, RegistryId};
use neume_pattern_transform::{PatternTransformContext, PatternTransformRegistry, realize_cell};
use neume_realize::{
    CandidateGeneratorRegistry, ConcreteEntityTrace, CorrespondenceBranch, CorrespondenceRecord,
    DerivationStep, ExactCost, HardConstraintRegistry, MaterializationDraft, MaterializationPlan,
    MaterializationRegistry, MaterializerName, OutputProvenance, OutputReference,
    RealizationEngine, RealizationPolicy, RealizationRequest, RealizationRequestSpec,
    RealizationResult, SoftPolicyRegistry, StructuralOperation, StructuralProvenance,
};
use neume_serial::{
    SERIAL_PACKAGE_ID, SERIAL_PACKAGE_VERSION, SERIAL_REALIZATION_PLAN_SORT, SerialPackageError,
    SerialRealizationPlan, decode_serial_realization_plan, serial_package_definition,
};
use neume_spectral::{
    MIDI_PROFILE_NAME, MidiApproximationMaterializer, SPECTRAL_PACKAGE_ID,
    SPECTRAL_PACKAGE_VERSION, SPECTRAL_REALIZATION_PLAN_SORT, SpectralPackageError,
    SpectralRealizationPlan, decode_spectral_realization_plan, midi_instrument_profile,
    spectral_candidate_target, spectral_package_definition,
};
use neume_stoch::SeedPath;
use neume_structure::{
    Analysis, AnalysisAuthority, AnalysisFrameRef, AnalysisKind, AnalysisMethod, AnalysisOverlay,
    AnalysisProvenance, AnalysisSpec, AnalysisStatus, CapabilityName, DeterministicSeedPath,
    EnsembleCapabilities, Entity, EntityId, EntityKey, EntityKind, ExtensionField, ExtensionKey,
    ExtensionPayload, ExtensionText, ExtensionValue, FiniteInterval, ModelContextRequirements,
    ModelRef, MusicalContext, MusicalDiagram, MusicalRegion, PackageRef, ProvenanceSource,
    RealizationKind, RegionSupport, SourceReference, TemporalContext, TheoryRef,
};
use neume_tonal::{
    ChordSymbol, KeyboardMaterializationSpec, KeyboardVoicingPlan, TONAL_FIGURATION_PLAN_SORT,
    TONAL_KEYBOARD_PLAN_SORT, TONAL_PACKAGE_ID, TONAL_PACKAGE_VERSION, TonalChord,
    TonalFigurationPlan, TonalPackageError, decode_keyboard_voicing_plan,
    decode_tonal_figuration_plan, register_keyboard_runtime, tonal_package_definition,
};
use neume_transform::{
    TransformClass, TransformName, TransformSignature, TransformSort, TransformSortName,
    TransformSortRef, TransformTerm, TransformTraceStep,
};

const REGISTRY_ID: &str = "org.neume.application.standard";
const KEYBOARD_POSITION_TICKS: i64 = 1_920;
const KEYBOARD_VELOCITY: u8 = 76;
const KEYBOARD_CHANNEL: u8 = 0;

/// Failure to assemble Neume's standard immutable package registry.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StandardAssemblyError {
    /// A built-in registry identity violated the stable-key contract.
    #[error("invalid bundled registry identity: {0}")]
    RegistryIdentity(String),
    /// A bundled tonal package could not be constructed.
    #[error("could not construct bundled tonal package: {0}")]
    TonalPackage(#[from] TonalPackageError),
    /// The bundled counterpoint package could not be constructed.
    #[error("could not construct bundled counterpoint package: {0}")]
    CounterpointPackage(#[from] CounterpointPackageError),
    /// The bundled serial package could not be constructed.
    #[error("could not construct bundled serial package: {0}")]
    SerialPackage(#[from] SerialPackageError),
    /// The bundled spectral package could not be constructed.
    #[error("could not construct bundled spectral package: {0}")]
    SpectralPackage(#[from] SpectralPackageError),
    /// The bundled directional modal package could not be constructed.
    #[error("could not construct bundled directional modal package: {0}")]
    ModalPackage(#[from] ModalPackageError),
    /// The bundled cyclic package could not be constructed.
    #[error("could not construct bundled cyclic package: {0}")]
    CyclicPackage(#[from] CyclicPackageError),
    /// The generic application root rejected the standard installation.
    #[error("could not assemble standard application: {0}")]
    Application(#[from] neume_app::CompositionRootError),
    /// A selected bundled package lacked a complete review record.
    #[error("could not verify bundled package reviews: {0}")]
    PackageReview(#[from] PackageReviewError),
}

fn assemble_standard() -> Result<ApplicationCompositionRoot, StandardAssemblyError> {
    assemble_with_transform_registry(Arc::new(neume_pattern_transform::default_registry()))
}

/// Assemble the standard package set with a complete caller-provided transform registry.
///
/// This is the application-edge seam used after extension preparation. The
/// standard native packages remain ordinary compile-time dependencies, while
/// the generic root retains only the supplied transform trait objects.
pub fn assemble_with_transform_registry(
    transforms: Arc<PatternTransformRegistry>,
) -> Result<ApplicationCompositionRoot, StandardAssemblyError> {
    let root = ApplicationCompositionRoot::assemble(
        RegistryId::new(REGISTRY_ID)
            .map_err(|error| StandardAssemblyError::RegistryIdentity(error.to_string()))?,
        [
            BundledPackage::new(counterpoint_package_definition()?)
                .with_realization(CounterpointRealizationBoundary),
            BundledPackage::new(cyclic_package_definition()?)
                .with_realization(CyclicRealizationBoundary),
            BundledPackage::new(modal_package_definition()?)
                .with_realization(ModalRealizationBoundary),
            BundledPackage::new(serial_package_definition()?)
                .with_realization(SerialRealizationBoundary),
            BundledPackage::new(spectral_package_definition()?)
                .with_realization(SpectralRealizationBoundary),
            BundledPackage::new(tonal_package_definition()?)
                .with_realization(TonalRealizationBoundary),
        ],
        transforms,
    )
    .map_err(StandardAssemblyError::from)?
    .with_runtime_providers(midi_provider::standard_runtime_providers());
    root.packages().review_records()?;
    Ok(root)
}

/// Return the process-wide immutable bundled composition root.
///
/// Certification and package registration run at most once. A failed
/// construction is cached and returned deterministically to every caller.
pub fn standard() -> Result<&'static ApplicationCompositionRoot, StandardAssemblyError> {
    static ROOT: OnceLock<Result<ApplicationCompositionRoot, StandardAssemblyError>> =
        OnceLock::new();
    match ROOT.get_or_init(assemble_standard) {
        Ok(root) => Ok(root),
        Err(error) => Err(error.clone()),
    }
}

/// Schedule through the standard bundled composition root.
///
/// # Errors
///
/// Returns package assembly, elaboration, realization, or generic scheduling
/// failures as one [`ScheduleError`] boundary.
pub fn schedule(program: &Program) -> Result<Schedule, ScheduleError> {
    standard()
        .map_err(|error| composition_schedule_error(&error))?
        .schedule(program)
}

/// Traced scheduling through the standard bundled composition root.
///
/// # Errors
///
/// Returns package assembly, elaboration, realization, or generic scheduling
/// failures as one [`ScheduleError`] boundary.
pub fn schedule_traced(program: &Program) -> Result<TracedSchedule, ScheduleError> {
    standard()
        .map_err(|error| composition_schedule_error(&error))?
        .schedule_traced(program)
}

fn composition_schedule_error(error: &StandardAssemblyError) -> ScheduleError {
    ScheduleError::Internal {
        detail: format!("application composition root: {error}"),
    }
}

#[derive(Clone, Copy, Debug)]
struct TonalRealizationBoundary;

#[derive(Clone, Copy, Debug)]
struct CounterpointRealizationBoundary;

#[derive(Clone, Copy, Debug)]
struct SerialRealizationBoundary;

#[derive(Clone, Copy, Debug)]
struct SpectralRealizationBoundary;

#[derive(Clone, Copy, Debug)]
struct ModalRealizationBoundary;

#[derive(Clone, Copy, Debug)]
struct CyclicRealizationBoundary;

impl neume_dsl::StructuralRealizationBoundary for CounterpointRealizationBoundary {
    fn realize(&self, program: &ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>> {
        let package = format!("{COUNTERPOINT_PACKAGE_ID}@{COUNTERPOINT_PACKAGE_VERSION}");
        let mut materializations = Vec::new();
        for (binding, expression) in &program.definitions {
            let DslType::RealizationRequest { source, .. } = &expression.ty else {
                continue;
            };
            let DslType::Domain {
                package: source_package,
                sort,
            } = source.as_ref()
            else {
                continue;
            };
            if source_package != &package || sort != COUNTERPOINT_PLAN_SORT {
                continue;
            }
            let CoreForm::Realize { value, .. } = &expression.form else {
                return Err(counterpoint_boundary_error(
                    binding,
                    "counterpoint realization request lost its source plan",
                ));
            };
            let encoded = value.value.as_ref().ok_or_else(|| {
                counterpoint_boundary_error(binding, "counterpoint plan is not structural")
            })?;
            let plan = decode_counterpoint_plan(encoded)
                .map_err(|error| counterpoint_boundary_error(binding, error))?;
            materializations.push(materialize_counterpoint_plan(binding, &plan)?);
        }
        Ok(materializations)
    }
}

fn materialize_counterpoint_plan(
    binding: &str,
    plan: &CounterpointPlan,
) -> Result<NamedMaterialization, Box<str>> {
    const FRAME_TICKS: i64 = 960;
    const VELOCITY: u8 = 76;
    let context = counterpoint_context(binding)
        .map_err(|error| counterpoint_boundary_error(binding, error))?;
    let policy = plan
        .realization_policy()
        .map_err(|error| counterpoint_boundary_error(binding, error))?;
    let requests = plan
        .frames()
        .iter()
        .enumerate()
        .map(|(position, frame)| {
            counterpoint_request(binding, &context, plan, frame, position, policy.clone())
                .map_err(|error| counterpoint_boundary_error(binding, error))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut generators = CandidateGeneratorRegistry::new();
    let mut hard = HardConstraintRegistry::new();
    let mut soft = SoftPolicyRegistry::new();
    plan.register_with(context, &mut generators, &mut hard, &mut soft)
        .map_err(|error| counterpoint_boundary_error(binding, error))?;
    let search = RealizationEngine::new(generators, hard, soft)
        .realize(&requests)
        .map_err(|error| counterpoint_boundary_error(binding, error))?;
    let mut materializers = MaterializationRegistry::new();
    materializers
        .register(
            CounterpointMaterializer::new(FRAME_TICKS, VELOCITY)
                .map_err(|error| counterpoint_boundary_error(binding, error))?,
        )
        .map_err(|error| counterpoint_boundary_error(binding, error))?;
    let materializer = MaterializerName::new("neume.genres.counterpoint.materializer.midi")
        .map_err(|error| counterpoint_boundary_error(binding, error))?;
    let segments = requests
        .iter()
        .enumerate()
        .map(|(position, request)| {
            let result = search
                .finalize(position, request)
                .map_err(|error| counterpoint_boundary_error(binding, error))?;
            let plan = materializers
                .materialize(&materializer, &result)
                .map_err(|error| counterpoint_boundary_error(binding, error))?;
            let offset = i64::try_from(position)
                .ok()
                .and_then(|position| FRAME_TICKS.checked_mul(position))
                .ok_or_else(|| {
                    counterpoint_boundary_error(binding, "counterpoint offset overflow")
                })?;
            NamedMaterializationSegment::new(offset, plan)
                .map_err(|error| counterpoint_boundary_error(binding, error))
        })
        .collect::<Result<Vec<_>, _>>()?;
    NamedMaterialization::sequence(binding, segments)
        .map_err(|error| counterpoint_boundary_error(binding, error))
}

fn counterpoint_context(binding: &str) -> Result<MusicalContext, Box<dyn std::error::Error>> {
    let theory = TheoryRef::new("neume.counterpoint.theory", "1")?;
    let model = ModelRef::new(
        &theory,
        "neume.counterpoint.model.satb",
        "1",
        ModelContextRequirements::new(),
    )?;
    Ok(MusicalContext::builder(
        theory,
        model,
        TemporalContext::Free,
        DeterministicSeedPath::root(stable_binding_seed(binding)),
    )
    .with_ensemble(EnsembleCapabilities::new().with_max_simultaneous_entities(4)?)
    .build()?)
}

fn counterpoint_request(
    binding: &str,
    context: &MusicalContext,
    plan: &CounterpointPlan,
    frame: &CounterpointHarmony,
    position: usize,
    policy: RealizationPolicy,
) -> Result<RealizationRequest, Box<dyn std::error::Error>> {
    let frame_description = match frame {
        CounterpointHarmony::Prescribed(pitches) => format!(
            "prescribed:{}",
            pitches
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ),
        CounterpointHarmony::Inferable => "inferable".to_owned(),
    };
    let entity = Entity::new(
        context,
        EntityKey::new(format!("{binding}.{position}.harmony"))?,
        EntityKind::new("neume.genres.counterpoint.harmony")?,
        ExtensionPayload::from_fields([ExtensionField::new(
            ExtensionKey::new("frame")?,
            ExtensionValue::Text(ExtensionText::new(frame_description)?),
        )])?,
    );
    let entity_id = entity.id();
    let mut builder = MusicalDiagram::builder(context);
    builder.add_entity(entity)?;
    let diagram = builder.build()?;
    let region = MusicalRegion::new(
        &diagram,
        RegionSupport::Interval(FiniteInterval::new(0, 960)?),
        [entity_id],
        [],
    )?;
    let package = PackageRef::new(
        COUNTERPOINT_PACKAGE_ID,
        COUNTERPOINT_PACKAGE_VERSION.to_string(),
    )?;
    let analysis = Analysis::new(
        context,
        &region,
        AnalysisSpec::new(
            AnalysisFrameRef::new("neume.counterpoint.frame", "1")?,
            AnalysisKind::new("neume.counterpoint.realization")?,
            ExtensionPayload::new(),
            AnalysisProvenance::new(
                AnalysisMethod::new("neume.counterpoint.authored")?,
                package.clone(),
                [],
                ExtensionPayload::new(),
            )?,
            AnalysisAuthority::Authored,
            AnalysisStatus::Prescriptive,
        ),
    )?;
    let analysis_id = analysis.id();
    let mut overlay = AnalysisOverlay::new(&region);
    overlay.add(analysis)?;
    let selected = overlay.select_for_realization(
        analysis_id,
        RealizationKind::new("neume.counterpoint.satb")?,
        ExtensionPayload::new(),
    )?;
    let sort = TransformSort::atom(TransformSortRef::new(
        package,
        context.model(),
        TransformSortName::new("harmony")?,
    ));
    let transform = TransformTerm::primitive(
        TransformSignature::new(sort.clone(), sort, TransformClass::TotalDeterministicPure),
        TransformName::new("neume.counterpoint.realize.satb")?,
        ExtensionPayload::new(),
        None,
    )?;
    let anchors = plan
        .spec()
        .anchors
        .iter()
        .filter(|anchor| anchor.position == position)
        .map(|anchor| anchor.realization_anchor(context, entity_id))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RealizationRequest::new(
        selected,
        RealizationRequestSpec::new(
            diagram,
            context.model().clone(),
            context.ensemble().clone(),
            transform,
            policy,
            DeterministicSeedPath::root(
                stable_binding_seed(binding)
                    .wrapping_add(u64::try_from(position)?)
                    .wrapping_add(9_001),
            ),
            StructuralProvenance::new(
                PackageRef::new(
                    COUNTERPOINT_PACKAGE_ID,
                    COUNTERPOINT_PACKAGE_VERSION.to_string(),
                )?,
                StructuralOperation::new("counterpoint.request")?,
                [ProvenanceSource::whole(SourceReference::new(format!(
                    "dsl.definition.{binding}"
                ))?)],
                ExtensionPayload::from_fields([
                    ExtensionField::new(
                        ExtensionKey::new("rule_family")?,
                        ExtensionValue::Text(ExtensionText::new(format!(
                            "{:?}",
                            plan.spec().tradition
                        ))?),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("position")?,
                        ExtensionValue::Count(u64::try_from(position)?),
                    ),
                ])?,
            )?,
        )
        .with_anchors(anchors),
    )?)
}

fn counterpoint_boundary_error(binding: &str, error: impl std::fmt::Display) -> Box<str> {
    format!("counterpoint plan `{binding}`: {error}").into_boxed_str()
}

impl neume_dsl::StructuralRealizationBoundary for CyclicRealizationBoundary {
    fn realize(&self, program: &ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>> {
        let package = format!("{CYCLIC_PACKAGE_ID}@{CYCLIC_PACKAGE_VERSION}");
        let mut materializations = Vec::new();
        for (binding, expression) in &program.definitions {
            let DslType::RealizationRequest { source, .. } = &expression.ty else {
                continue;
            };
            let DslType::Domain {
                package: source_package,
                sort,
            } = source.as_ref()
            else {
                continue;
            };
            if source_package != &package || sort != CYCLIC_PLAN_SORT {
                continue;
            }
            let CoreForm::Realize { value, .. } = &expression.form else {
                return Err(cyclic_boundary_error(
                    binding,
                    "cyclic realization request lost its source plan",
                ));
            };
            let encoded = value.value.as_ref().ok_or_else(|| {
                cyclic_boundary_error(binding, "cyclic realization plan is not structural")
            })?;
            let plan = decode_cyclic_package_plan(encoded)
                .map_err(|error| cyclic_boundary_error(binding, error))?;
            materializations.push(materialize_cyclic_plan(binding, &plan)?);
        }
        Ok(materializations)
    }
}

#[derive(Clone)]
struct CyclicOutput {
    event: MidiEvent,
    concrete: EntityId,
    decisions: ExtensionPayload,
}

fn materialize_cyclic_plan(
    binding: &str,
    plan: &CyclicPackagePlan,
) -> Result<NamedMaterialization, Box<str>> {
    let seed = stable_binding_seed(binding).wrapping_add(7_007);
    let context = cyclic_context_with_capacity(plan.ensemble(), seed, plan.maximum_parts())
        .map_err(|error| cyclic_boundary_error(binding, error))?;
    let realized = realize_cyclic_in_context(plan.ensemble(), context)
        .map_err(|error| cyclic_boundary_error(binding, error))?;
    let result = realized.structural();
    let role_index =
        ExtensionKey::new("role_index").map_err(|error| cyclic_boundary_error(binding, error))?;
    let boundary_index = ExtensionKey::new("boundary_index")
        .map_err(|error| cyclic_boundary_error(binding, error))?;
    let concrete_for =
        |kind: &str, index_key: &ExtensionKey, index: usize| -> Result<EntityId, Box<str>> {
            result
                .concrete()
                .entities()
                .find(|entity| {
                    entity.kind().as_str() == kind
                        && entity.payload().get(index_key)
                            == Some(&ExtensionValue::Count(
                                u64::try_from(index).unwrap_or(u64::MAX),
                            ))
                })
                .map(Entity::id)
                .ok_or_else(|| {
                    cyclic_boundary_error(
                        binding,
                        format!("global result omitted concrete `{kind}` index {index}"),
                    )
                })
        };
    let mut outputs = Vec::new();
    for (index, (name, pattern)) in realized.role_patterns().iter().enumerate() {
        let role = &plan.ensemble().roles()[index];
        let concrete = concrete_for("neume.cyclic.complementary_role", &role_index, index)?;
        for event in pattern.events() {
            outputs.push(CyclicOutput {
                event: *event,
                concrete,
                decisions: cyclic_event_evidence(
                    plan,
                    event,
                    "complementary_role",
                    name,
                    role.phases(),
                    None,
                )
                .map_err(|error| cyclic_boundary_error(binding, error))?,
            });
        }
    }
    for (index, stroke) in plan.ensemble().boundary().iter().enumerate() {
        let concrete = concrete_for("neume.cyclic.boundary_role", &boundary_index, index)?;
        for event in
            realized.punctuation().events().iter().filter(|event| {
                event.pitch() == stroke.pitch() && event.channel() == stroke.channel()
            })
        {
            outputs.push(CyclicOutput {
                event: *event,
                concrete,
                decisions: cyclic_event_evidence(
                    plan,
                    event,
                    "boundary_role",
                    stroke.role(),
                    &[stroke.phase()],
                    Some(stroke.level()),
                )
                .map_err(|error| cyclic_boundary_error(binding, error))?,
            });
        }
    }
    outputs.sort_by_key(|output| output.event.start_tick());
    let pattern = Pattern::from_events(
        outputs.iter().map(|output| output.event),
        format!("{binding}-cyclic-ensemble"),
    );
    let provenance = outputs
        .iter()
        .enumerate()
        .map(|(position, output)| {
            OutputProvenance::from_result(
                result,
                OutputReference::Event(position),
                output.concrete,
                ExtensionPayload::from_fields([
                    ExtensionField::new(
                        ExtensionKey::new("start")?,
                        ExtensionValue::Integer(output.event.start_tick()),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("duration")?,
                        ExtensionValue::Integer(output.event.duration_ticks()),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("pitch")?,
                        ExtensionValue::Integer(i64::from(output.event.pitch())),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("velocity")?,
                        ExtensionValue::Integer(i64::from(output.event.velocity())),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("channel")?,
                        ExtensionValue::Integer(i64::from(output.event.channel())),
                    ),
                ])?,
                output.decisions.clone(),
            )
            .map_err(Into::into)
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()
        .map_err(|error| cyclic_boundary_error(binding, error))?;
    let materialization = MaterializationPlan::new(
        result,
        MaterializationDraft {
            pattern,
            controls: Vec::new(),
            provenance,
        },
    )
    .map_err(|error| cyclic_boundary_error(binding, error))?;
    Ok(NamedMaterialization::new(binding, materialization))
}

fn cyclic_event_evidence(
    plan: &CyclicPackagePlan,
    event: &MidiEvent,
    output_kind: &str,
    role: &str,
    owned_phases: &[u32],
    boundary_level: Option<u8>,
) -> Result<ExtensionPayload, Box<dyn std::error::Error>> {
    let ensemble = plan.ensemble();
    let phase = ensemble.cycle().phase_of(event.start_tick());
    let cycle = u32::try_from(
        event
            .start_tick()
            .div_euclid(ensemble.cycle().cycle_ticks()),
    )?;
    let mut cursor = 0_u32;
    let density = ensemble
        .form()
        .ordered_sections()
        .into_iter()
        .find(|section| {
            let start = cursor;
            cursor = cursor.saturating_add(section.cycles());
            start <= cycle && cycle < cursor
        })
        .map(neume_cyclic::CycleSection::density)
        .ok_or("cyclic output lies outside hierarchy")?;
    Ok(ExtensionPayload::from_fields([
        ExtensionField::new(
            ExtensionKey::new("source_identity")?,
            ExtensionValue::Text(ExtensionText::new(&ensemble.source_cycle().name)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("output_kind")?,
            ExtensionValue::Symbol(ExtensionKey::new(output_kind)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("role")?,
            ExtensionValue::Text(ExtensionText::new(role)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("owned_phases")?,
            ExtensionValue::Sequence(
                owned_phases
                    .iter()
                    .map(|phase| ExtensionValue::Count(u64::from(*phase)))
                    .collect(),
            ),
        ),
        ExtensionField::new(
            ExtensionKey::new("phase")?,
            ExtensionValue::Count(u64::from(phase)),
        ),
        ExtensionField::new(
            ExtensionKey::new("cycle_anchor")?,
            ExtensionValue::Count(u64::from(ensemble.cycle().anchor())),
        ),
        ExtensionField::new(
            ExtensionKey::new("density")?,
            ExtensionValue::Text(ExtensionText::new(density.name())?),
        ),
        ExtensionField::new(
            ExtensionKey::new("density_numerator")?,
            ExtensionValue::Count(u64::from(density.numerator())),
        ),
        ExtensionField::new(
            ExtensionKey::new("density_denominator")?,
            ExtensionValue::Count(u64::from(density.denominator())),
        ),
        ExtensionField::new(
            ExtensionKey::new("boundary_level")?,
            ExtensionValue::Count(u64::from(boundary_level.unwrap_or(0))),
        ),
        ExtensionField::new(
            ExtensionKey::new("maximum_parts")?,
            ExtensionValue::Count(u64::from(plan.maximum_parts())),
        ),
    ])?)
}

fn cyclic_boundary_error(binding: &str, error: impl std::fmt::Display) -> Box<str> {
    format!("cyclic realization plan `{binding}`: {error}").into_boxed_str()
}

impl neume_dsl::StructuralRealizationBoundary for ModalRealizationBoundary {
    fn realize(&self, program: &ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>> {
        let package = format!("{MODAL_PACKAGE_ID}@{MODAL_PACKAGE_VERSION}");
        let mut materializations = Vec::new();
        for (binding, expression) in &program.definitions {
            let DslType::RealizationRequest { source, .. } = &expression.ty else {
                continue;
            };
            let DslType::Domain {
                package: source_package,
                sort,
            } = source.as_ref()
            else {
                continue;
            };
            if source_package != &package || sort != MODAL_REALIZATION_PLAN_SORT {
                continue;
            }
            let CoreForm::Realize { value, .. } = &expression.form else {
                return Err(modal_boundary_error(
                    binding,
                    "modal realization request lost its source plan",
                ));
            };
            let encoded = value.value.as_ref().ok_or_else(|| {
                modal_boundary_error(binding, "modal realization plan is not structural")
            })?;
            let plan = decode_modal_realization_plan(encoded)
                .map_err(|error| modal_boundary_error(binding, error))?;
            materializations.push(materialize_modal_plan(binding, &plan)?);
        }
        Ok(materializations)
    }
}

fn materialize_modal_plan(
    binding: &str,
    plan: &ModalRealizationPlan,
) -> Result<NamedMaterialization, Box<str>> {
    let context = modal_context(binding).map_err(|error| modal_boundary_error(binding, error))?;
    let request = modal_request(binding, &context, plan)
        .map_err(|error| modal_boundary_error(binding, error))?;
    let events = plan
        .realize_midi()
        .map_err(|error| modal_boundary_error(binding, error))?;
    let result = modal_result(binding, &context, plan, &events, &request)
        .map_err(|error| modal_boundary_error(binding, error))?;
    let pattern = Pattern::from_events(
        events.iter().map(|realized| realized.event),
        format!("{binding}-directional-modal"),
    );
    let traces = result
        .traces()
        .iter()
        .map(ConcreteEntityTrace::concrete_entity_id)
        .collect::<Vec<_>>();
    let provenance = events
        .iter()
        .enumerate()
        .map(|(position, realized)| {
            OutputProvenance::from_result(
                &result,
                OutputReference::Event(position),
                traces[position],
                modal_event_output_evidence(realized)?,
                modal_event_structural_evidence(realized)?,
            )
            .map_err(Into::into)
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()
        .map_err(|error| modal_boundary_error(binding, error))?;
    let materialization = MaterializationPlan::new(
        &result,
        MaterializationDraft {
            pattern,
            controls: Vec::new(),
            provenance,
        },
    )
    .map_err(|error| modal_boundary_error(binding, error))?;
    Ok(NamedMaterialization::new(binding, materialization))
}

fn modal_context(binding: &str) -> Result<MusicalContext, Box<dyn std::error::Error>> {
    let theory = TheoryRef::new("neume.modal.theory", "1")?;
    let model = ModelRef::new(
        &theory,
        "neume.modal.model.fixed_midi",
        "1",
        ModelContextRequirements::new(),
    )?;
    Ok(MusicalContext::builder(
        theory,
        model,
        TemporalContext::Free,
        DeterministicSeedPath::root(stable_binding_seed(binding)),
    )
    .with_ensemble(EnsembleCapabilities::new().with_max_simultaneous_entities(1)?)
    .build()?)
}

fn modal_request(
    binding: &str,
    context: &MusicalContext,
    plan: &ModalRealizationPlan,
) -> Result<RealizationRequest, Box<dyn std::error::Error>> {
    let evidence = modal_plan_evidence(plan)?;
    let entity = Entity::new(
        context,
        EntityKey::new(format!("{binding}.directional_route"))?,
        EntityKind::new("neume.modal.directional_route")?,
        evidence.clone(),
    );
    let entity_id = entity.id();
    let mut builder = MusicalDiagram::builder(context);
    builder.add_entity(entity)?;
    let diagram = builder.build()?;
    let positions = plan
        .route()
        .movements
        .iter()
        .map(|movement| movement.positions.len())
        .sum::<usize>();
    let end = i64::try_from(positions)?
        .checked_mul(plan.step_ticks())
        .ok_or("modal route duration overflow")?
        .max(1);
    let region = MusicalRegion::new(
        &diagram,
        RegionSupport::Interval(FiniteInterval::new(0, end)?),
        [entity_id],
        [],
    )?;
    let package = PackageRef::new(MODAL_PACKAGE_ID, MODAL_PACKAGE_VERSION.to_string())?;
    let analysis = Analysis::new(
        context,
        &region,
        AnalysisSpec::new(
            AnalysisFrameRef::new("neume.modal.frame.directional_route", "1")?,
            AnalysisKind::new("neume.modal.authored_directional_route")?,
            evidence.clone(),
            AnalysisProvenance::new(
                AnalysisMethod::new("neume.modal.authored_framework_route")?,
                package.clone(),
                [],
                evidence.clone(),
            )?,
            AnalysisAuthority::Authored,
            AnalysisStatus::Prescriptive,
        ),
    )?;
    let analysis_id = analysis.id();
    let mut overlay = AnalysisOverlay::new(&region);
    overlay.add(analysis)?;
    let selected = overlay.select_for_realization(
        analysis_id,
        RealizationKind::new("neume.modal.fixed_midi")?,
        evidence.clone(),
    )?;
    let source_sort = TransformSort::atom(TransformSortRef::new(
        package.clone(),
        context.model(),
        TransformSortName::new("directional_route")?,
    ));
    let target_sort = TransformSort::atom(TransformSortRef::new(
        package.clone(),
        context.model(),
        TransformSortName::new("fixed_midi")?,
    ));
    let transform = TransformTerm::primitive(
        TransformSignature::new(
            source_sort,
            target_sort,
            TransformClass::TotalDeterministicPure,
        ),
        TransformName::new("neume.modal.realize.fixed_midi")?,
        evidence.clone(),
        None,
    )?;
    Ok(RealizationRequest::new(
        selected,
        RealizationRequestSpec::new(
            diagram,
            context.model().clone(),
            context.ensemble().clone(),
            transform,
            RealizationPolicy::new([], [])?,
            DeterministicSeedPath::root(stable_binding_seed(binding).wrapping_add(6_006)),
            modal_provenance(binding, "modal.request", plan)?,
        ),
    )?)
}

fn modal_result(
    binding: &str,
    context: &MusicalContext,
    plan: &ModalRealizationPlan,
    events: &[ModalMidiEvent],
    request: &RealizationRequest,
) -> Result<RealizationResult, Box<dyn std::error::Error>> {
    let abstract_diagram = request.abstract_material();
    let abstract_id = abstract_diagram
        .entities()
        .next()
        .map(Entity::id)
        .ok_or("modal request has no abstract route entity")?;
    let mut concrete_builder = MusicalDiagram::builder(context);
    let mut concrete_ids = Vec::with_capacity(events.len());
    for (position, event) in events.iter().enumerate() {
        let entity = Entity::new(
            context,
            EntityKey::new(format!("{binding}.event.{position}"))?,
            EntityKind::new("neume.modal.fixed_midi_event")?,
            modal_event_structural_evidence(event)?,
        );
        concrete_ids.push(entity.id());
        concrete_builder.add_entity(entity)?;
    }
    let concrete = concrete_builder.build()?;
    let branches = concrete_ids
        .iter()
        .copied()
        .zip(events)
        .map(|(concrete, event)| {
            Ok(CorrespondenceBranch::new(
                abstract_id,
                concrete,
                modal_event_structural_evidence(event)?,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let correspondence = CorrespondenceRecord::new(
        abstract_diagram,
        &concrete,
        branches,
        modal_provenance(binding, "modal.correspondence", plan)?,
    )?;
    let trace_step = TransformTraceStep::new(
        request.id(),
        context.id(),
        request.transform().clone(),
        [abstract_id],
        concrete_ids.clone(),
        PackageRef::new(MODAL_PACKAGE_ID, MODAL_PACKAGE_VERSION.to_string())?,
        modal_plan_evidence(plan)?,
    )?;
    let derivation = DerivationStep::new(
        request.id(),
        [],
        trace_step.clone(),
        modal_plan_evidence(plan)?,
        modal_provenance(binding, "modal.derivation", plan)?,
    )?;
    let traces = concrete_ids
        .iter()
        .copied()
        .map(|concrete| {
            ConcreteEntityTrace::new(
                concrete,
                [abstract_id],
                correspondence.id(),
                derivation.id(),
                trace_step.id(),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RealizationResult::new(
        request,
        abstract_diagram,
        concrete,
        correspondence,
        [derivation],
        traces,
        [],
        ExactCost::zero(),
        [],
        modal_provenance(binding, "modal.result", plan)?,
    )?)
}

fn modal_plan_evidence(
    plan: &ModalRealizationPlan,
) -> Result<ExtensionPayload, Box<dyn std::error::Error>> {
    let movements = plan
        .route()
        .movements
        .iter()
        .map(|movement| {
            let (kind, reference, direction) = modal_movement_identity(&movement.kind);
            Ok(ExtensionValue::Record(ExtensionPayload::from_fields([
                ExtensionField::new(
                    ExtensionKey::new("label")?,
                    ExtensionValue::Text(ExtensionText::new(&movement.label)?),
                ),
                ExtensionField::new(
                    ExtensionKey::new("kind")?,
                    ExtensionValue::Symbol(ExtensionKey::new(kind)?),
                ),
                ExtensionField::new(
                    ExtensionKey::new("reference")?,
                    ExtensionValue::Text(ExtensionText::new(reference.unwrap_or(""))?),
                ),
                ExtensionField::new(
                    ExtensionKey::new("direction")?,
                    ExtensionValue::Symbol(ExtensionKey::new(direction.unwrap_or("none"))?),
                ),
                ExtensionField::new(
                    ExtensionKey::new("register_band")?,
                    ExtensionValue::Text(ExtensionText::new(
                        movement.register_band.as_deref().unwrap_or(""),
                    )?),
                ),
            ])?))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    Ok(ExtensionPayload::from_fields([
        ExtensionField::new(
            ExtensionKey::new("framework")?,
            ExtensionValue::Text(ExtensionText::new(plan.framework().name())?),
        ),
        ExtensionField::new(
            ExtensionKey::new("tuning_reference")?,
            ExtensionValue::Text(ExtensionText::new(plan.framework().tuning_reference())?),
        ),
        ExtensionField::new(
            ExtensionKey::new("route")?,
            ExtensionValue::Text(ExtensionText::new(&plan.route().name)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("gesture_policy")?,
            ExtensionValue::Symbol(ExtensionKey::new(plan.gesture_policy().as_str())?),
        ),
        ExtensionField::new(
            ExtensionKey::new("target")?,
            ExtensionValue::Symbol(ExtensionKey::new("fixed_midi")?),
        ),
        ExtensionField::new(
            ExtensionKey::new("movements")?,
            ExtensionValue::Sequence(movements),
        ),
    ])?)
}

fn modal_event_structural_evidence(
    event: &ModalMidiEvent,
) -> Result<ExtensionPayload, Box<dyn std::error::Error>> {
    Ok(ExtensionPayload::from_fields([
        ExtensionField::new(
            ExtensionKey::new("framework")?,
            ExtensionValue::Text(ExtensionText::new(&event.framework)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("movement_index")?,
            ExtensionValue::Count(u64::try_from(event.movement_index)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("position_index")?,
            ExtensionValue::Count(u64::try_from(event.position_index)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("movement_label")?,
            ExtensionValue::Text(ExtensionText::new(&event.movement_label)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("movement_kind")?,
            ExtensionValue::Symbol(ExtensionKey::new(event.movement_kind)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("movement_reference")?,
            ExtensionValue::Text(ExtensionText::new(
                event.movement_reference.as_deref().unwrap_or(""),
            )?),
        ),
        ExtensionField::new(
            ExtensionKey::new("direction")?,
            ExtensionValue::Symbol(ExtensionKey::new(
                event.direction.map_or("none", modal_direction_name),
            )?),
        ),
        ExtensionField::new(
            ExtensionKey::new("register_band")?,
            ExtensionValue::Text(ExtensionText::new(
                event.register_band.as_deref().unwrap_or(""),
            )?),
        ),
        ExtensionField::new(
            ExtensionKey::new("degree")?,
            ExtensionValue::Count(u64::from(event.degree)),
        ),
        ExtensionField::new(
            ExtensionKey::new("register")?,
            ExtensionValue::Integer(i64::from(event.register)),
        ),
        ExtensionField::new(
            ExtensionKey::new("continuous_gestures")?,
            ExtensionValue::Count(u64::try_from(event.continuous_gestures)?),
        ),
        ExtensionField::new(
            ExtensionKey::new("gesture_policy")?,
            ExtensionValue::Symbol(ExtensionKey::new(event.gesture_policy.as_str())?),
        ),
    ])?)
}

fn modal_event_output_evidence(
    event: &ModalMidiEvent,
) -> Result<ExtensionPayload, Box<dyn std::error::Error>> {
    Ok(ExtensionPayload::from_fields([
        ExtensionField::new(
            ExtensionKey::new("start")?,
            ExtensionValue::Integer(event.event.start_tick()),
        ),
        ExtensionField::new(
            ExtensionKey::new("duration")?,
            ExtensionValue::Integer(event.event.duration_ticks()),
        ),
        ExtensionField::new(
            ExtensionKey::new("pitch")?,
            ExtensionValue::Integer(i64::from(event.event.pitch())),
        ),
        ExtensionField::new(
            ExtensionKey::new("velocity")?,
            ExtensionValue::Integer(i64::from(event.event.velocity())),
        ),
    ])?)
}

fn modal_movement_identity(
    kind: &neume_modal::MovementKind,
) -> (&'static str, Option<&str>, Option<&'static str>) {
    match kind {
        neume_modal::MovementKind::Establish { pole } => ("establish", Some(pole), None),
        neume_modal::MovementKind::Approach { pole } => ("approach", Some(pole), None),
        neume_modal::MovementKind::Dwell { pole } => ("dwell", Some(pole), None),
        neume_modal::MovementKind::Traverse { direction } => {
            ("traverse", None, Some(modal_direction_name(*direction)))
        }
        neume_modal::MovementKind::Gesture { gesture } => ("gesture", Some(gesture), None),
        neume_modal::MovementKind::Cadence { cadence } => ("cadence", Some(cadence), None),
    }
}

const fn modal_direction_name(direction: neume_modal::MelodicDirection) -> &'static str {
    match direction {
        neume_modal::MelodicDirection::Ascending => "ascending",
        neume_modal::MelodicDirection::Descending => "descending",
    }
}

fn modal_provenance(
    binding: &str,
    operation: &str,
    plan: &ModalRealizationPlan,
) -> Result<StructuralProvenance, Box<dyn std::error::Error>> {
    Ok(StructuralProvenance::new(
        PackageRef::new(MODAL_PACKAGE_ID, MODAL_PACKAGE_VERSION.to_string())?,
        StructuralOperation::new(operation)?,
        [ProvenanceSource::whole(SourceReference::new(format!(
            "dsl.definition.{binding}"
        ))?)],
        modal_plan_evidence(plan)?,
    )?)
}

fn modal_boundary_error(binding: &str, error: impl std::fmt::Display) -> Box<str> {
    format!("modal realization plan `{binding}`: {error}").into_boxed_str()
}

impl neume_dsl::StructuralRealizationBoundary for SerialRealizationBoundary {
    fn realize(&self, program: &ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>> {
        let package = format!("{SERIAL_PACKAGE_ID}@{SERIAL_PACKAGE_VERSION}");
        let mut materializations = Vec::new();
        for (binding, expression) in &program.definitions {
            let DslType::RealizationRequest { source, .. } = &expression.ty else {
                continue;
            };
            let DslType::Domain {
                package: source_package,
                sort,
            } = source.as_ref()
            else {
                continue;
            };
            if source_package != &package || sort != SERIAL_REALIZATION_PLAN_SORT {
                continue;
            }
            let CoreForm::Realize { value, .. } = &expression.form else {
                return Err(serial_boundary_error(
                    binding,
                    "serial realization request lost its source plan",
                ));
            };
            let encoded = value.value.as_ref().ok_or_else(|| {
                serial_boundary_error(binding, "serial realization plan is not structural")
            })?;
            let plan = decode_serial_realization_plan(encoded)
                .map_err(|error| serial_boundary_error(binding, error))?;
            materializations.push(materialize_serial_plan(binding, &plan)?);
        }
        Ok(materializations)
    }
}

fn materialize_serial_plan(
    binding: &str,
    plan: &SerialRealizationPlan,
) -> Result<NamedMaterialization, Box<str>> {
    let context = serial_context(binding).map_err(|error| serial_boundary_error(binding, error))?;
    let request = serial_request(binding, &context, plan)
        .map_err(|error| serial_boundary_error(binding, error))?;
    let result = serial_result(binding, &context, plan, &request)
        .map_err(|error| serial_boundary_error(binding, error))?;
    let events = plan
        .series()
        .pitch_classes()
        .into_iter()
        .enumerate()
        .map(|(position, pitch_class)| {
            let pitch = plan
                .pitch_target()
                .realize_pitch(position, pitch_class)
                .ok_or("serial pitch target omitted an ordered position")?;
            MidiEvent::new(
                plan.rhythm_target().onsets()[position],
                plan.rhythm_target().durations()[position],
                pitch,
                plan.rhythm_target().velocities()[position],
                0,
            )
            .map_err(|error| error.to_string())
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| serial_boundary_error(binding, error))?;
    let pattern = Pattern::from_events(events, format!("{binding}-serial"));
    let traces = result
        .traces()
        .iter()
        .map(ConcreteEntityTrace::concrete_entity_id)
        .collect::<Vec<_>>();
    let provenance = pattern
        .events()
        .iter()
        .enumerate()
        .map(|(position, event)| {
            let entity = traces[position];
            OutputProvenance::from_result(
                &result,
                OutputReference::Event(position),
                entity,
                ExtensionPayload::from_fields([
                    ExtensionField::new(
                        ExtensionKey::new("start")?,
                        ExtensionValue::Integer(event.start_tick()),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("duration")?,
                        ExtensionValue::Integer(event.duration_ticks()),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("pitch")?,
                        ExtensionValue::Integer(i64::from(event.pitch())),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("velocity")?,
                        ExtensionValue::Integer(i64::from(event.velocity())),
                    ),
                ])?,
                ExtensionPayload::from_fields([
                    ExtensionField::new(
                        ExtensionKey::new("ordered_position")?,
                        ExtensionValue::Count(u64::try_from(position)?),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("partition")?,
                        ExtensionValue::Count(u64::try_from(serial_partition(position, plan))?),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("row_form")?,
                        ExtensionValue::Text(ExtensionText::new(plan.form().label())?),
                    ),
                ])?,
            )
            .map_err(Into::into)
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()
        .map_err(|error| serial_boundary_error(binding, error))?;
    let materialization = MaterializationPlan::new(
        &result,
        MaterializationDraft {
            pattern,
            controls: Vec::new(),
            provenance,
        },
    )
    .map_err(|error| serial_boundary_error(binding, error))?;
    Ok(NamedMaterialization::new(binding, materialization))
}

fn serial_context(binding: &str) -> Result<MusicalContext, Box<dyn std::error::Error>> {
    let theory = TheoryRef::new("neume.serial.theory", "1")?;
    let model = ModelRef::new(
        &theory,
        "neume.serial.model.ordered_midi",
        "1",
        ModelContextRequirements::new(),
    )?;
    Ok(MusicalContext::builder(
        theory,
        model,
        TemporalContext::Free,
        DeterministicSeedPath::root(stable_binding_seed(binding)),
    )
    .with_ensemble(EnsembleCapabilities::new().with_max_simultaneous_entities(16)?)
    .build()?)
}

fn serial_request(
    binding: &str,
    context: &MusicalContext,
    plan: &SerialRealizationPlan,
) -> Result<RealizationRequest, Box<dyn std::error::Error>> {
    let entity = Entity::new(
        context,
        EntityKey::new(format!("{binding}.ordered_series"))?,
        EntityKind::new("neume.serial.ordered_series")?,
        serial_plan_evidence(plan)?,
    );
    let entity_id = entity.id();
    let mut builder = MusicalDiagram::builder(context);
    builder.add_entity(entity)?;
    let diagram = builder.build()?;
    let end = plan
        .rhythm_target()
        .onsets()
        .iter()
        .zip(plan.rhythm_target().durations())
        .map(|(onset, duration)| onset.saturating_add(*duration))
        .max()
        .unwrap_or(1)
        .max(1);
    let region = MusicalRegion::new(
        &diagram,
        RegionSupport::Interval(FiniteInterval::new(0, end)?),
        [entity_id],
        [],
    )?;
    let package = PackageRef::new(SERIAL_PACKAGE_ID, SERIAL_PACKAGE_VERSION.to_string())?;
    let analysis = Analysis::new(
        context,
        &region,
        AnalysisSpec::new(
            AnalysisFrameRef::new("neume.serial.frame.ordered_series", "1")?,
            AnalysisKind::new("neume.serial.explicit_realization")?,
            serial_plan_evidence(plan)?,
            AnalysisProvenance::new(
                AnalysisMethod::new("neume.serial.authored_targets")?,
                package.clone(),
                [],
                ExtensionPayload::new(),
            )?,
            AnalysisAuthority::Authored,
            AnalysisStatus::Prescriptive,
        ),
    )?;
    let analysis_id = analysis.id();
    let mut overlay = AnalysisOverlay::new(&region);
    overlay.add(analysis)?;
    let selected = overlay.select_for_realization(
        analysis_id,
        RealizationKind::new("neume.serial.ordered_midi")?,
        serial_plan_evidence(plan)?,
    )?;
    let source_sort = TransformSort::atom(TransformSortRef::new(
        package.clone(),
        context.model(),
        TransformSortName::new("ordered_series")?,
    ));
    let target_sort = TransformSort::atom(TransformSortRef::new(
        package.clone(),
        context.model(),
        TransformSortName::new("ordered_midi")?,
    ));
    let transform = TransformTerm::primitive(
        TransformSignature::new(
            source_sort,
            target_sort,
            TransformClass::TotalDeterministicPure,
        ),
        TransformName::new("neume.serial.realize.ordered_midi")?,
        serial_plan_evidence(plan)?,
        None,
    )?;
    Ok(RealizationRequest::new(
        selected,
        RealizationRequestSpec::new(
            diagram,
            context.model().clone(),
            context.ensemble().clone(),
            transform,
            RealizationPolicy::new([], [])?,
            DeterministicSeedPath::root(stable_binding_seed(binding).wrapping_add(4_004)),
            serial_provenance(binding, "serial.request", plan)?,
        ),
    )?)
}

fn serial_result(
    binding: &str,
    context: &MusicalContext,
    plan: &SerialRealizationPlan,
    request: &RealizationRequest,
) -> Result<RealizationResult, Box<dyn std::error::Error>> {
    let abstract_diagram = request.abstract_material();
    let abstract_id = abstract_diagram
        .entities()
        .next()
        .map(Entity::id)
        .ok_or("serial request has no abstract entity")?;
    let mut concrete_builder = MusicalDiagram::builder(context);
    let mut concrete_ids = Vec::with_capacity(plan.series().len());
    for (position, pitch_class) in plan.series().pitch_classes().into_iter().enumerate() {
        let pitch = plan
            .pitch_target()
            .realize_pitch(position, pitch_class)
            .ok_or("serial pitch target omitted an ordered position")?;
        let entity = Entity::new(
            context,
            EntityKey::new(format!("{binding}.event.{position}"))?,
            EntityKind::new("neume.serial.ordered_midi_event")?,
            ExtensionPayload::from_fields([
                ExtensionField::new(
                    ExtensionKey::new("ordered_position")?,
                    ExtensionValue::Count(u64::try_from(position)?),
                ),
                ExtensionField::new(
                    ExtensionKey::new("partition")?,
                    ExtensionValue::Count(u64::try_from(serial_partition(position, plan))?),
                ),
                ExtensionField::new(
                    ExtensionKey::new("pitch_class")?,
                    ExtensionValue::Count(u64::from(pitch_class)),
                ),
                ExtensionField::new(
                    ExtensionKey::new("midi_note")?,
                    ExtensionValue::Integer(i64::from(pitch)),
                ),
                ExtensionField::new(
                    ExtensionKey::new("row_form")?,
                    ExtensionValue::Text(ExtensionText::new(plan.form().label())?),
                ),
            ])?,
        );
        concrete_ids.push(entity.id());
        concrete_builder.add_entity(entity)?;
    }
    let concrete = concrete_builder.build()?;
    let branches = concrete_ids
        .iter()
        .copied()
        .enumerate()
        .map(|(position, concrete)| {
            Ok(CorrespondenceBranch::new(
                abstract_id,
                concrete,
                ExtensionPayload::from_fields([
                    ExtensionField::new(
                        ExtensionKey::new("ordered_position")?,
                        ExtensionValue::Count(u64::try_from(position)?),
                    ),
                    ExtensionField::new(
                        ExtensionKey::new("partition")?,
                        ExtensionValue::Count(u64::try_from(serial_partition(position, plan))?),
                    ),
                ])?,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let correspondence = CorrespondenceRecord::new(
        abstract_diagram,
        &concrete,
        branches,
        serial_provenance(binding, "serial.correspondence", plan)?,
    )?;
    let trace_step = TransformTraceStep::new(
        request.id(),
        context.id(),
        request.transform().clone(),
        [abstract_id],
        concrete_ids.clone(),
        PackageRef::new(SERIAL_PACKAGE_ID, SERIAL_PACKAGE_VERSION.to_string())?,
        serial_plan_evidence(plan)?,
    )?;
    let derivation = DerivationStep::new(
        request.id(),
        [],
        trace_step.clone(),
        serial_plan_evidence(plan)?,
        serial_provenance(binding, "serial.derivation", plan)?,
    )?;
    let traces = concrete_ids
        .iter()
        .copied()
        .map(|concrete| {
            ConcreteEntityTrace::new(
                concrete,
                [abstract_id],
                correspondence.id(),
                derivation.id(),
                trace_step.id(),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RealizationResult::new(
        request,
        abstract_diagram,
        concrete,
        correspondence,
        [derivation],
        traces,
        [],
        ExactCost::zero(),
        [],
        serial_provenance(binding, "serial.result", plan)?,
    )?)
}

fn serial_partition(position: usize, plan: &SerialRealizationPlan) -> usize {
    let mut boundary = 0;
    for (partition, size) in plan.partitions().iter().copied().enumerate() {
        boundary += size;
        if position < boundary {
            return partition;
        }
    }
    plan.partitions().len().saturating_sub(1)
}

fn serial_plan_evidence(
    plan: &SerialRealizationPlan,
) -> Result<ExtensionPayload, Box<dyn std::error::Error>> {
    let counts = |values: Vec<u8>| {
        ExtensionValue::Sequence(
            values
                .into_iter()
                .map(|value| ExtensionValue::Count(u64::from(value)))
                .collect(),
        )
    };
    Ok(ExtensionPayload::from_fields([
        ExtensionField::new(
            ExtensionKey::new("source_row")?,
            counts(plan.source().pitch_classes()),
        ),
        ExtensionField::new(
            ExtensionKey::new("realized_row")?,
            counts(plan.series().pitch_classes()),
        ),
        ExtensionField::new(
            ExtensionKey::new("row_form")?,
            ExtensionValue::Text(ExtensionText::new(plan.form().label())?),
        ),
        ExtensionField::new(
            ExtensionKey::new("row_operation")?,
            ExtensionValue::Symbol(ExtensionKey::new(plan.form().operation())?),
        ),
        ExtensionField::new(
            ExtensionKey::new("partitions")?,
            ExtensionValue::Sequence(
                plan.partitions()
                    .iter()
                    .map(|size| Ok(ExtensionValue::Count(u64::try_from(*size)?)))
                    .collect::<Result<Vec<_>, std::num::TryFromIntError>>()?,
            ),
        ),
        ExtensionField::new(
            ExtensionKey::new("pitch_target")?,
            ExtensionValue::Symbol(ExtensionKey::new("register_path")?),
        ),
        ExtensionField::new(
            ExtensionKey::new("rhythm_target")?,
            ExtensionValue::Symbol(ExtensionKey::new("event_rhythm")?),
        ),
    ])?)
}

fn serial_provenance(
    binding: &str,
    operation: &str,
    plan: &SerialRealizationPlan,
) -> Result<StructuralProvenance, Box<dyn std::error::Error>> {
    Ok(StructuralProvenance::new(
        PackageRef::new(SERIAL_PACKAGE_ID, SERIAL_PACKAGE_VERSION.to_string())?,
        StructuralOperation::new(operation)?,
        [ProvenanceSource::whole(SourceReference::new(format!(
            "dsl.definition.{binding}"
        ))?)],
        serial_plan_evidence(plan)?,
    )?)
}

fn serial_boundary_error(binding: &str, error: impl std::fmt::Display) -> Box<str> {
    format!("serial realization plan `{binding}`: {error}").into_boxed_str()
}

impl neume_dsl::StructuralRealizationBoundary for SpectralRealizationBoundary {
    fn realize(&self, program: &ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>> {
        let package = format!("{SPECTRAL_PACKAGE_ID}@{SPECTRAL_PACKAGE_VERSION}");
        let mut materializations = Vec::new();
        for (binding, expression) in &program.definitions {
            let DslType::RealizationRequest { source, .. } = &expression.ty else {
                continue;
            };
            let DslType::Domain {
                package: source_package,
                sort,
            } = source.as_ref()
            else {
                continue;
            };
            if source_package != &package || sort != SPECTRAL_REALIZATION_PLAN_SORT {
                continue;
            }
            let CoreForm::Realize {
                value,
                realizer,
                seed,
                ..
            } = &expression.form
            else {
                return Err(spectral_boundary_error(
                    binding,
                    "spectral realization request lost its source plan",
                ));
            };
            let CoreForm::Component { identity, .. } = &realizer.form else {
                return Err(spectral_boundary_error(
                    binding,
                    "spectral realization request lost its target component",
                ));
            };
            if identity.component == "neume.spectral.realizer.exact_ratio" {
                return Err(spectral_boundary_error(
                    binding,
                    "exact-ratio output is continuous structural material; use the RatioMaterializer API instead of the MIDI voice scheduler",
                ));
            }
            if identity.component != "neume.spectral.realizer.midi_approximation" {
                return Err(spectral_boundary_error(
                    binding,
                    format!("unsupported spectral realizer `{}`", identity.component),
                ));
            }
            let encoded = value.value.as_ref().ok_or_else(|| {
                spectral_boundary_error(binding, "spectral realization plan is not structural")
            })?;
            let plan = decode_spectral_realization_plan(encoded)
                .map_err(|error| spectral_boundary_error(binding, error))?;
            materializations.push(materialize_spectral_plan(binding, &plan, *seed)?);
        }
        Ok(materializations)
    }
}

fn materialize_spectral_plan(
    binding: &str,
    plan: &SpectralRealizationPlan,
    seed: u64,
) -> Result<NamedMaterialization, Box<str>> {
    let duration = plan
        .retuning()
        .and_then(|trajectory| trajectory.points().last())
        .map_or(1_920, |point| point.tick.max(1));
    let context = spectral_context(binding, plan, seed)
        .map_err(|error| spectral_boundary_error(binding, error))?;
    let request = spectral_request(binding, &context, plan, duration, seed)
        .map_err(|error| spectral_boundary_error(binding, error))?;
    let mut generators = CandidateGeneratorRegistry::new();
    plan.register_with(context, &mut generators)
        .map_err(|error| spectral_boundary_error(binding, error))?;
    let search = RealizationEngine::new(
        generators,
        HardConstraintRegistry::new(),
        SoftPolicyRegistry::new(),
    )
    .realize(std::slice::from_ref(&request))
    .map_err(|error| spectral_boundary_error(binding, error))?;
    let target = spectral_candidate_target(search.selected()[0].candidate())
        .map_err(|error| spectral_boundary_error(binding, error))?;
    if target != "midi_12edo_approximation" {
        return Err(spectral_boundary_error(
            binding,
            format!("fixed-MIDI context selected unexpected target `{target}`"),
        ));
    }
    let result = search
        .finalize(0, &request)
        .map_err(|error| spectral_boundary_error(binding, error))?;
    let mut materializers = MaterializationRegistry::<MidiEvent>::new();
    materializers
        .register(
            MidiApproximationMaterializer::new(duration, 80)
                .map_err(|error| spectral_boundary_error(binding, error))?,
        )
        .map_err(|error| spectral_boundary_error(binding, error))?;
    let materialization = materializers
        .materialize(
            &MaterializerName::new("neume.spectral.materializer.midi")
                .map_err(|error| spectral_boundary_error(binding, error))?,
            &result,
        )
        .map_err(|error| spectral_boundary_error(binding, error))?;
    Ok(NamedMaterialization::new(binding, materialization))
}

fn spectral_context(
    _binding: &str,
    plan: &SpectralRealizationPlan,
    seed: u64,
) -> Result<MusicalContext, Box<dyn std::error::Error>> {
    let theory = TheoryRef::new("neume.spectral.theory", "1")?;
    let model = ModelRef::new(
        &theory,
        "neume.spectral.model.midi_approximation",
        "1",
        ModelContextRequirements::new(),
    )?;
    let polyphony = u32::try_from(plan.sonority().len())?;
    Ok(MusicalContext::builder(
        theory,
        model,
        TemporalContext::Free,
        DeterministicSeedPath::root(seed),
    )
    .with_ensemble(
        EnsembleCapabilities::new()
            .with_max_simultaneous_entities(polyphony)?
            .with_instrument_profile(
                CapabilityName::new(MIDI_PROFILE_NAME)?,
                midi_instrument_profile(polyphony)?,
            )?,
    )
    .build()?)
}

fn spectral_request(
    binding: &str,
    context: &MusicalContext,
    plan: &SpectralRealizationPlan,
    duration: i64,
    seed: u64,
) -> Result<RealizationRequest, Box<dyn std::error::Error>> {
    let evidence = spectral_plan_evidence(plan)?;
    let entity = Entity::new(
        context,
        EntityKey::new(format!("spectral.source.{binding}"))?,
        EntityKind::new("neume.spectral.realization_plan")?,
        evidence.clone(),
    );
    let entity_id = entity.id();
    let mut builder = MusicalDiagram::builder(context);
    builder.add_entity(entity)?;
    let diagram = builder.build()?;
    let region = MusicalRegion::new(
        &diagram,
        RegionSupport::Interval(FiniteInterval::new(0, duration)?),
        [entity_id],
        [],
    )?;
    let package = PackageRef::new(SPECTRAL_PACKAGE_ID, SPECTRAL_PACKAGE_VERSION.to_string())?;
    let analysis = Analysis::new(
        context,
        &region,
        AnalysisSpec::new(
            AnalysisFrameRef::new("neume.spectral.frame.exact_plan", "1")?,
            AnalysisKind::new("neume.spectral.authored_process")?,
            evidence.clone(),
            AnalysisProvenance::new(
                AnalysisMethod::new("neume.spectral.authored_exact_ratios")?,
                package.clone(),
                [],
                evidence.clone(),
            )?,
            AnalysisAuthority::Authored,
            AnalysisStatus::Prescriptive,
        ),
    )?;
    let analysis_id = analysis.id();
    let mut overlay = AnalysisOverlay::new(&region);
    overlay.add(analysis)?;
    let selected = overlay.select_for_realization(
        analysis_id,
        RealizationKind::new("neume.spectral.midi_approximation")?,
        evidence.clone(),
    )?;
    let sort = TransformSort::atom(TransformSortRef::new(
        package.clone(),
        context.model(),
        TransformSortName::new("realization_plan")?,
    ));
    let transform = TransformTerm::primitive(
        TransformSignature::new(sort.clone(), sort, TransformClass::TotalDeterministicPure),
        TransformName::new("neume.spectral.realize.midi_approximation")?,
        evidence.clone(),
        None,
    )?;
    Ok(RealizationRequest::new(
        selected,
        RealizationRequestSpec::new(
            diagram,
            context.model().clone(),
            context.ensemble().clone(),
            transform,
            plan.realization_policy()?,
            DeterministicSeedPath::root(seed),
            StructuralProvenance::new(
                package,
                StructuralOperation::new("neume.spectral.request")?,
                [ProvenanceSource::whole(SourceReference::new(format!(
                    "dsl.definition.{binding}"
                ))?)],
                evidence,
            )?,
        ),
    )?)
}

fn spectral_plan_evidence(
    plan: &SpectralRealizationPlan,
) -> Result<ExtensionPayload, Box<dyn std::error::Error>> {
    let ratio_value = |ratio: neume_structure::TuningRatio| {
        ExtensionValue::Record(
            ExtensionPayload::from_fields([
                ExtensionField::new(
                    ExtensionKey::new("numerator").expect("built-in key is valid"),
                    ExtensionValue::Count(ratio.numerator()),
                ),
                ExtensionField::new(
                    ExtensionKey::new("denominator").expect("built-in key is valid"),
                    ExtensionValue::Count(ratio.denominator()),
                ),
            ])
            .expect("exact ratio evidence is valid"),
        )
    };
    Ok(ExtensionPayload::from_fields([
        ExtensionField::new(
            ExtensionKey::new("source_ratios")?,
            ExtensionValue::Sequence(
                plan.sonority()
                    .ratios()
                    .iter()
                    .copied()
                    .map(ratio_value)
                    .collect(),
            ),
        ),
        ExtensionField::new(
            ExtensionKey::new("amplitude_ratios")?,
            ExtensionValue::Sequence(plan.amplitudes().iter().copied().map(ratio_value).collect()),
        ),
        ExtensionField::new(
            ExtensionKey::new("reference_midi")?,
            ExtensionValue::Count(u64::from(plan.reference_midi())),
        ),
        ExtensionField::new(
            ExtensionKey::new("approximation_criterion")?,
            ExtensionValue::Text(ExtensionText::new("nearest_twelve_edo_semitone")?),
        ),
        ExtensionField::new(
            ExtensionKey::new("retuning_points")?,
            ExtensionValue::Count(
                plan.retuning()
                    .map_or(0, |trajectory| trajectory.points().len())
                    .try_into()?,
            ),
        ),
        ExtensionField::new(
            ExtensionKey::new("exact_target_capability")?,
            ExtensionValue::Text(ExtensionText::new(if plan.retuning().is_some() {
                "per_entity_continuous"
            } else {
                "per_entity_stepwise"
            })?),
        ),
        ExtensionField::new(
            ExtensionKey::new("selected_target_capability")?,
            ExtensionValue::Text(ExtensionText::new("fixed_midi_discrete")?),
        ),
    ])?)
}

fn spectral_boundary_error(binding: &str, error: impl std::fmt::Display) -> Box<str> {
    format!("spectral realization plan `{binding}`: {error}").into_boxed_str()
}

impl neume_dsl::StructuralRealizationBoundary for TonalRealizationBoundary {
    fn realize(&self, program: &ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>> {
        let package = format!("{TONAL_PACKAGE_ID}@{TONAL_PACKAGE_VERSION}");
        let mut materializations = Vec::new();
        for (binding, expression) in &program.definitions {
            let DslType::Domain {
                package: expression_package,
                sort,
            } = &expression.ty
            else {
                continue;
            };
            if expression_package != &package {
                continue;
            }
            let value = expression.value.as_ref().ok_or_else(|| {
                format!("typed tonal plan `{binding}` has no compile-time package value")
                    .into_boxed_str()
            })?;
            let materialization = match sort.as_str() {
                TONAL_KEYBOARD_PLAN_SORT => {
                    let plan = decode_keyboard_voicing_plan(value)
                        .map_err(|error| boundary_error(binding, error))?;
                    materialize_keyboard_plan(binding, &plan)?
                }
                TONAL_FIGURATION_PLAN_SORT => {
                    let plan = decode_tonal_figuration_plan(value)
                        .map_err(|error| boundary_error(binding, error))?;
                    materialize_figuration_plan(binding, &plan)?
                }
                _ => continue,
            };
            materializations.push(materialization);
        }
        Ok(materializations)
    }
}

fn materialize_keyboard_plan(
    binding: &str,
    plan: &KeyboardVoicingPlan,
) -> Result<NamedMaterialization, Box<str>> {
    let context = musical_context(binding).map_err(|error| boundary_error(binding, error))?;
    let policy = plan
        .realization_policy()
        .map_err(|error| boundary_error(binding, error))?;
    let requests = plan
        .progression()
        .iter()
        .enumerate()
        .map(|(position, chord)| {
            realization_request(binding, &context, chord, position, policy.clone())
                .map_err(|error| boundary_error(binding, error))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut generators = CandidateGeneratorRegistry::new();
    let mut hard = HardConstraintRegistry::new();
    let mut soft = SoftPolicyRegistry::new();
    let mut materializers = MaterializationRegistry::new();
    let materialization = KeyboardMaterializationSpec::new(
        KEYBOARD_POSITION_TICKS,
        KEYBOARD_VELOCITY,
        KEYBOARD_CHANNEL,
    )
    .map_err(|error| boundary_error(binding, error))?;
    let registration = register_keyboard_runtime(
        plan,
        context,
        materialization,
        &mut generators,
        &mut hard,
        &mut soft,
        &mut materializers,
    )
    .map_err(|error| boundary_error(binding, error))?;
    let search = RealizationEngine::new(generators, hard, soft)
        .realize(&requests)
        .map_err(|error| boundary_error(binding, error))?;

    let segments = requests
        .iter()
        .enumerate()
        .map(|(position, request)| {
            let result = search
                .finalize(position, request)
                .map_err(|error| boundary_error(binding, error))?;
            let plan = materializers
                .materialize(registration.materializer(), &result)
                .map_err(|error| boundary_error(binding, error))?;
            let position =
                i64::try_from(position).map_err(|error| boundary_error(binding, error))?;
            let offset = KEYBOARD_POSITION_TICKS
                .checked_mul(position)
                .ok_or_else(|| boundary_error(binding, "progression offset overflow"))?;
            NamedMaterializationSegment::new(offset, plan)
                .map_err(|error| boundary_error(binding, error))
        })
        .collect::<Result<Vec<_>, Box<str>>>()?;

    NamedMaterialization::sequence(binding, segments)
        .map_err(|error| boundary_error(binding, error))
}

fn materialize_figuration_plan(
    binding: &str,
    plan: &TonalFigurationPlan,
) -> Result<NamedMaterialization, Box<str>> {
    let harmony = plan.harmony();
    let context = musical_context(binding).map_err(|error| boundary_error(binding, error))?;
    let policy = harmony
        .realization_policy()
        .map_err(|error| boundary_error(binding, error))?;
    let requests = harmony
        .progression()
        .iter()
        .enumerate()
        .map(|(position, chord)| {
            realization_request(binding, &context, chord, position, policy.clone())
                .map_err(|error| boundary_error(binding, error))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut generators = CandidateGeneratorRegistry::new();
    let mut hard = HardConstraintRegistry::new();
    let mut soft = SoftPolicyRegistry::new();
    harmony
        .register_with(context, &mut generators, &mut hard, &mut soft)
        .map_err(|error| boundary_error(binding, error))?;
    let search = RealizationEngine::new(generators, hard, soft)
        .realize(&requests)
        .map_err(|error| boundary_error(binding, error))?;

    let progression = harmony.progression();
    let segments = requests
        .iter()
        .enumerate()
        .map(|(position, request)| {
            let result = search
                .finalize(position, request)
                .map_err(|error| boundary_error(binding, error))?;
            let next = progression.get(position + 1).unwrap_or(&progression[0]);
            let harmonic = TonalPositionHarmony {
                current: &progression[position],
                next,
            };
            let transform_context = PatternTransformContext {
                span: KEYBOARD_POSITION_TICKS,
                cycle: Meter::standard().to_cycle(),
                ppq: u32::try_from(PPQ).expect("the built-in PPQ fits u32"),
                channel: KEYBOARD_CHANNEL,
                voice_name: binding.to_owned(),
                seed_path: SeedPath::root(
                    stable_binding_seed(binding)
                        .wrapping_add(u64::try_from(position).unwrap_or(u64::MAX)),
                ),
                seed_occurrence: 0,
                seed_override: None,
            };
            let range = harmony.spec().range;
            let pattern = realize_cell(
                plan.cell(),
                &harmonic,
                (range.low, range.high),
                plan.velocities(),
                1,
                &transform_context,
            )
            .map_err(|error| boundary_error(binding, error))?;
            let materialization =
                figuration_materialization(binding, plan.cell_name(), position, &result, pattern)?;
            let position =
                i64::try_from(position).map_err(|error| boundary_error(binding, error))?;
            let offset = KEYBOARD_POSITION_TICKS
                .checked_mul(position)
                .ok_or_else(|| boundary_error(binding, "progression offset overflow"))?;
            NamedMaterializationSegment::new(offset, materialization)
                .map_err(|error| boundary_error(binding, error))
        })
        .collect::<Result<Vec<_>, Box<str>>>()?;

    NamedMaterialization::sequence(binding, segments)
        .map_err(|error| boundary_error(binding, error))
}

struct TonalPositionHarmony<'a> {
    current: &'a TonalChord,
    next: &'a TonalChord,
}

impl TonalPositionHarmony<'_> {
    fn chord_at(&self, tick: Ticks) -> &TonalChord {
        if tick >= KEYBOARD_POSITION_TICKS {
            self.next
        } else {
            self.current
        }
    }
}

impl HarmonicContext for TonalPositionHarmony<'_> {
    fn name(&self) -> &'static str {
        "tonal-figuration-position"
    }

    fn pitch_classes_at(&self, tick: Ticks) -> Vec<u8> {
        self.chord_at(tick)
            .realize()
            .pitch_classes()
            .into_iter()
            .collect()
    }

    fn root_at(&self, tick: Ticks) -> u8 {
        self.chord_at(tick).root().pitch_class().value() as u8
    }
}

fn figuration_materialization(
    binding: &str,
    cell_name: &str,
    position: usize,
    result: &RealizationResult,
    pattern: Pattern<MidiEvent>,
) -> Result<MaterializationPlan<MidiEvent>, Box<str>> {
    let concrete = result
        .concrete()
        .entities()
        .map(|entity| (entity.id(), entity_midi_note(entity)))
        .collect::<Vec<_>>();
    let fallback = concrete
        .first()
        .map(|(entity, _)| *entity)
        .ok_or_else(|| boundary_error(binding, "figuration result has no concrete entity"))?;
    let mut provenance = Vec::with_capacity(pattern.len());
    for (index, event) in pattern.events().iter().enumerate() {
        let entity = concrete
            .iter()
            .find(|(_, note)| note.is_some_and(|note| note % 12 == event.pitch() % 12))
            .map_or(fallback, |(entity, _)| *entity);
        let fingerprint = ExtensionPayload::from_fields([
            ExtensionField::new(
                ExtensionKey::new("start").map_err(|error| boundary_error(binding, error))?,
                ExtensionValue::Integer(event.start_tick()),
            ),
            ExtensionField::new(
                ExtensionKey::new("duration").map_err(|error| boundary_error(binding, error))?,
                ExtensionValue::Integer(event.duration_ticks()),
            ),
            ExtensionField::new(
                ExtensionKey::new("pitch").map_err(|error| boundary_error(binding, error))?,
                ExtensionValue::Integer(i64::from(event.pitch())),
            ),
            ExtensionField::new(
                ExtensionKey::new("velocity").map_err(|error| boundary_error(binding, error))?,
                ExtensionValue::Integer(i64::from(event.velocity())),
            ),
            ExtensionField::new(
                ExtensionKey::new("channel").map_err(|error| boundary_error(binding, error))?,
                ExtensionValue::Integer(i64::from(event.channel())),
            ),
        ])
        .map_err(|error| boundary_error(binding, error))?;
        let decisions = ExtensionPayload::from_fields([
            ExtensionField::new(
                ExtensionKey::new("figuration_cell")
                    .map_err(|error| boundary_error(binding, error))?,
                ExtensionValue::Text(
                    ExtensionText::new(cell_name)
                        .map_err(|error| boundary_error(binding, error))?,
                ),
            ),
            ExtensionField::new(
                ExtensionKey::new("progression_position")
                    .map_err(|error| boundary_error(binding, error))?,
                ExtensionValue::Integer(
                    i64::try_from(position).map_err(|error| boundary_error(binding, error))?,
                ),
            ),
        ])
        .map_err(|error| boundary_error(binding, error))?;
        provenance.push(
            OutputProvenance::from_result(
                result,
                OutputReference::Event(index),
                entity,
                fingerprint,
                decisions,
            )
            .map_err(|error| boundary_error(binding, error))?,
        );
    }
    MaterializationPlan::new(
        result,
        MaterializationDraft {
            pattern,
            controls: Vec::new(),
            provenance,
        },
    )
    .map_err(|error| boundary_error(binding, error))
}

fn entity_midi_note(entity: &Entity) -> Option<u8> {
    let key = ExtensionKey::new("midi_note").ok()?;
    let ExtensionValue::Integer(value) = entity.payload().get(&key)? else {
        return None;
    };
    u8::try_from(*value).ok()
}

fn musical_context(binding: &str) -> Result<MusicalContext, Box<dyn std::error::Error>> {
    let theory = TheoryRef::new("neume.tonal.theory", "1")?;
    let model = ModelRef::new(
        &theory,
        "neume.tonal.model.keyboard",
        "1",
        ModelContextRequirements::new(),
    )?;
    Ok(MusicalContext::builder(
        theory,
        model,
        TemporalContext::Free,
        DeterministicSeedPath::root(stable_binding_seed(binding)),
    )
    .with_ensemble(EnsembleCapabilities::new().with_max_simultaneous_entities(8)?)
    .build()?)
}

fn realization_request(
    binding: &str,
    context: &MusicalContext,
    chord: &TonalChord,
    position: usize,
    policy: RealizationPolicy,
) -> Result<RealizationRequest, Box<dyn std::error::Error>> {
    let request_provenance = provenance(binding, chord, &policy)?;
    let entity = Entity::new(
        context,
        EntityKey::new(format!("{binding}.{position}"))?,
        EntityKind::new("neume.tonal.chord")?,
        ExtensionPayload::from_fields([ExtensionField::new(
            ExtensionKey::new("symbol")?,
            ExtensionValue::Text(ExtensionText::new(ChordSymbol::from(chord.clone()).emit())?),
        )])?,
    );
    let entity_id = entity.id();
    let mut builder = MusicalDiagram::builder(context);
    builder.add_entity(entity)?;
    let diagram = builder.build()?;
    let region = MusicalRegion::new(
        &diagram,
        RegionSupport::Interval(FiniteInterval::new(0, KEYBOARD_POSITION_TICKS)?),
        [entity_id],
        [],
    )?;
    let analysis = Analysis::new(
        context,
        &region,
        AnalysisSpec::new(
            AnalysisFrameRef::new("neume.tonal.frame", "1")?,
            AnalysisKind::new("neume.tonal.keyboard_voicing")?,
            ExtensionPayload::new(),
            AnalysisProvenance::new(
                AnalysisMethod::new("neume.tonal.authored")?,
                PackageRef::new(TONAL_PACKAGE_ID, TONAL_PACKAGE_VERSION.to_string())?,
                [],
                ExtensionPayload::new(),
            )?,
            AnalysisAuthority::Authored,
            AnalysisStatus::Prescriptive,
        ),
    )?;
    let analysis_id = analysis.id();
    let mut overlay = AnalysisOverlay::new(&region);
    overlay.add(analysis)?;
    let selected = overlay.select_for_realization(
        analysis_id,
        RealizationKind::new("neume.tonal.keyboard")?,
        ExtensionPayload::new(),
    )?;
    let sort = TransformSort::atom(TransformSortRef::new(
        PackageRef::new(TONAL_PACKAGE_ID, TONAL_PACKAGE_VERSION.to_string())?,
        context.model(),
        TransformSortName::new("chord")?,
    ));
    let transform = TransformTerm::primitive(
        TransformSignature::new(sort.clone(), sort, TransformClass::TotalDeterministicPure),
        TransformName::new("neume.tonal.realize.keyboard")?,
        ExtensionPayload::new(),
        None,
    )?;
    let position_seed = u64::try_from(position)?;
    Ok(RealizationRequest::new(
        selected,
        RealizationRequestSpec::new(
            diagram,
            context.model().clone(),
            context.ensemble().clone(),
            transform,
            policy,
            DeterministicSeedPath::root(
                stable_binding_seed(binding)
                    .wrapping_add(position_seed)
                    .wrapping_add(1),
            ),
            request_provenance,
        ),
    )?)
}

fn provenance(
    binding: &str,
    chord: &TonalChord,
    policy: &RealizationPolicy,
) -> Result<StructuralProvenance, Box<dyn std::error::Error>> {
    let symbols = |values: Vec<&str>| -> Result<ExtensionValue, Box<dyn std::error::Error>> {
        Ok(ExtensionValue::Sequence(
            values
                .into_iter()
                .map(ExtensionKey::new)
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .map(ExtensionValue::Symbol)
                .collect(),
        ))
    };
    Ok(StructuralProvenance::new(
        PackageRef::new(TONAL_PACKAGE_ID, TONAL_PACKAGE_VERSION.to_string())?,
        StructuralOperation::new("keyboard.request")?,
        [ProvenanceSource::whole(SourceReference::new(format!(
            "dsl.definition.{binding}"
        ))?)],
        ExtensionPayload::from_fields([
            ExtensionField::new(
                ExtensionKey::new("source_sonority")?,
                ExtensionValue::Text(ExtensionText::new(ChordSymbol::from(chord.clone()).emit())?),
            ),
            ExtensionField::new(
                ExtensionKey::new("hard_constraints")?,
                symbols(
                    policy
                        .hard_constraints()
                        .iter()
                        .map(|constraint| constraint.kind().as_str())
                        .collect(),
                )?,
            ),
            ExtensionField::new(
                ExtensionKey::new("soft_policies")?,
                symbols(
                    policy
                        .soft_terms()
                        .iter()
                        .map(|term| term.kind().as_str())
                        .collect(),
                )?,
            ),
            ExtensionField::new(
                ExtensionKey::new("tie_break_order")?,
                symbols(
                    policy
                        .tie_break_order()
                        .iter()
                        .map(neume_realize::SoftPolicyKind::as_str)
                        .collect(),
                )?,
            ),
        ])?,
    )?)
}

fn stable_binding_seed(binding: &str) -> u64 {
    binding.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn boundary_error(binding: &str, error: impl std::fmt::Display) -> Box<str> {
    format!("tonal keyboard plan `{binding}`: {error}").into_boxed_str()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn bundled_foreign_ranges_prepare_both_controller_curves() {
        let source = include_str!("../../../examples/small/effects/foreign_delay.neu");
        let score = neume_dsl::parse(source).unwrap();
        let scheduled = schedule(&score).unwrap();
        for (name, low, high) in [("feedback_cc", 0, 95), ("mix_cc", 16, 110)] {
            let expected = std::array::from_fn(|cc| (low + (cc * (high - low) + 63) / 127) as u8);
            assert_eq!(scheduled.midi_cc_maps[name], expected);
        }
    }

    fn two_named_plans() -> Program {
        neume_dsl::parse(
            "@bars 2\n\
             use org.neume.tonal.western exposing [chord_symbol, keyboard_voicing_plan]\n\
             bus synth : synth 'default'\n\
             opening = keyboard_voicing_plan([chord_symbol('Dm7'), chord_symbol('G7')], texture=:drop2, low=48, high=84, maximum_candidates=12)\n\
             release = keyboard_voicing_plan([chord_symbol('Cmaj7')], texture=:shell, low=48, high=84, voices=3, doubling=:none, maximum_candidates=12)\n\
             voice pads on synth = opening\n\
             voice answer on synth = release\n",
        )
        .expect("fixture parses")
    }

    #[test]
    fn discovers_every_typed_plan_without_binding_conventions() {
        let schedule = standard()
            .expect("standard packages assemble")
            .schedule(&two_named_plans())
            .expect("typed plans schedule");

        assert_eq!(schedule.materializations["opening"].segments().len(), 2);
        assert_eq!(schedule.materializations["release"].segments().len(), 1);
        assert_eq!(schedule.voices["pads"].len(), 8);
        assert_eq!(schedule.voices["answer"].len(), 3);
    }

    #[test]
    fn standard_root_is_certified_only_once() {
        let first = standard().expect("standard root assembles");
        let second = standard().expect("standard root remains available");
        assert!(std::ptr::eq(first, second));
        let records = first
            .packages()
            .review_records()
            .expect("the actual standard selection has complete reviews");
        assert_eq!(records.len(), first.packages().packages().len());
    }

    #[test]
    fn ordinary_package_free_program_uses_the_same_root() {
        let program =
            neume_dsl::parse("bus synth : synth 'default'\nvoice lead on synth = \"60 62\"\n")
                .expect("fixture parses");
        let schedule = schedule(&program).expect("ordinary scheduling remains supported");
        assert_eq!(schedule.voices["lead"].len(), 2);
        assert!(schedule.materializations.is_empty());
    }

    #[test]
    fn counterpoint_plan_uses_the_public_package_and_generic_scheduler() {
        let program = neume_dsl::parse(
            "@bars 2\n\
             use org.neume.traditions.counterpoint exposing [frame, ranges, anchor, satb_plan, transpose, satb]\n\
             bus choir : synth 'default'\n\
             domains = ranges(bass=[48, 48], tenor=[55, 55], alto=[60, 62], soprano=[64, 67])\n\
             plan = satb_plan([frame([0, 4, 7]), frame([0, 7, 11])], ranges=domains, anchors=[anchor(:bass, 0, 48), anchor(:tenor, 0, 55), anchor(:soprano, 0, 64), anchor(:bass, 1, 48), anchor(:tenor, 1, 55), anchor(:soprano, 1, 67)], rules=:chorale, motion_weight=2, maximum_candidates=32) |> transpose(semitones=0)\n\
             realized = realize(plan, with=satb(), seed=17)\n\
             voice ensemble on choir = realized\n",
        )
        .expect("counterpoint source parses");
        let root = standard().expect("standard packages assemble");
        let expanded = neume_dsl::elaborate(&program, root.packages())
            .expect("counterpoint package components elaborate");
        assert!(
            expanded
                .canonical()
                .contains("neume.counterpoint.transform.transpose")
        );

        let schedule = root
            .schedule(&program)
            .expect("typed SATB plan realizes and schedules");
        assert_eq!(schedule.materializations["realized"].segments().len(), 2);
        assert_eq!(schedule.voices["ensemble"].len(), 8);
        assert_eq!(
            schedule.voices["ensemble"]
                .events()
                .iter()
                .map(MidiEvent::channel)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([0, 1, 2, 3])
        );
        for segment in schedule.materializations["realized"].segments() {
            let realization = segment.plan().realization();
            assert_eq!(realization.traces().len(), 4);
            assert_eq!(
                realization.provenance().package().key(),
                COUNTERPOINT_PACKAGE_ID
            );
        }
    }

    #[test]
    fn serial_plan_requires_explicit_targets_and_retains_order_evidence() {
        let program = neume_dsl::parse(
            "@bars 2\n\
             use org.neume.theory.pitch_class_set_serial exposing [ordered_series, series_retrograde, register_path, event_rhythm, realization_plan, ordered_midi]\n\
             bus keys : synth 'fm_epiano'\n\
             source = ordered_series([0, 1, 4, 2])\n\
             row = source |> series_retrograde()\n\
             register_target = register_path([60, 64, 67, 72])\n\
             timing_target = event_rhythm([0, 240, 600, 960], durations=[180, 300, 180, 420], velocities=[84, 70, 90, 76])\n\
             plan = realization_plan(row, source=source, form=:retrograde, parameter=0, partitions=[2, 2], registers=register_target, timing=timing_target)\n\
             realized = realize(plan, with=ordered_midi(), seed=23)\n\
             voice line on keys = realized\n",
        )
        .expect("serial realization source parses");
        let root = standard().expect("standard packages assemble");
        let expanded = neume_dsl::elaborate(&program, root.packages())
            .expect("serial target components elaborate");
        assert!(
            expanded
                .canonical()
                .contains("neume.serial.transform.series_retrograde")
        );
        let schedule = root
            .schedule(&program)
            .expect("explicit serial realization schedules");
        assert_eq!(schedule.voices["line"].len(), 4);
        assert_eq!(
            schedule.voices["line"]
                .events()
                .iter()
                .map(|event| event.pitch() % 12)
                .collect::<Vec<_>>(),
            [2, 4, 1, 0]
        );
        let result = schedule.materializations["realized"].segments()[0]
            .plan()
            .realization();
        assert_eq!(result.traces().len(), 4);
        assert_eq!(result.correspondence().branches().len(), 4);
        assert_eq!(
            result.provenance().package().key(),
            "org.neume.theory.pitch_class_set_serial"
        );
    }

    #[test]
    fn spectral_plan_selects_midi_without_discarding_exact_ratios() {
        let source = include_str!("../../../examples/book/spectral/inharmonic-breath.neu");
        let program = neume_dsl::parse(source).expect("spectral realization source parses");
        let root = standard().expect("standard packages assemble");
        let expanded = neume_dsl::elaborate(&program, root.packages())
            .expect("spectral package components elaborate");
        assert!(
            expanded
                .canonical()
                .contains("neume.spectral.transform.with_retuning")
        );
        let schedule = root
            .schedule(&program)
            .expect("spectral approximation realizes and schedules");
        assert_eq!(
            schedule.voices["inharmonic_breath"]
                .events()
                .iter()
                .map(MidiEvent::pitch)
                .collect::<Vec<_>>(),
            [45, 47, 49, 51, 52, 55]
        );
        let result = schedule.materializations["rendered"].segments()[0]
            .plan()
            .realization();
        assert_eq!(result.traces().len(), 6);
        assert_eq!(result.correspondence().branches().len(), 6);
        assert_eq!(result.provenance().package().key(), SPECTRAL_PACKAGE_ID);
        let ratio_key = ExtensionKey::new("frequency_ratio").unwrap();
        let voice_key = ExtensionKey::new("voice").unwrap();
        let numerator_key = ExtensionKey::new("numerator").unwrap();
        let denominator_key = ExtensionKey::new("denominator").unwrap();
        let mut ratios = result
            .concrete()
            .entities()
            .map(|entity| {
                let ExtensionValue::Count(voice) =
                    entity.payload().get(&voice_key).expect("voice exists")
                else {
                    panic!("voice must be an exact count");
                };
                let ExtensionValue::Record(ratio) = entity
                    .payload()
                    .get(&ratio_key)
                    .expect("ratio evidence exists")
                else {
                    panic!("frequency ratio must be an exact record");
                };
                let ExtensionValue::Count(numerator) =
                    ratio.get(&numerator_key).expect("numerator exists")
                else {
                    panic!("numerator must be exact");
                };
                let ExtensionValue::Count(denominator) =
                    ratio.get(&denominator_key).expect("denominator exists")
                else {
                    panic!("denominator must be exact");
                };
                (*voice, (*numerator, *denominator))
            })
            .collect::<Vec<_>>();
        ratios.sort_by_key(|(voice, _)| *voice);
        let ratios = ratios
            .into_iter()
            .map(|(_, ratio)| ratio)
            .collect::<Vec<_>>();
        assert_eq!(ratios, [(1, 1), (9, 8), (5, 4), (11, 8), (3, 2), (7, 4)]);
    }
}
