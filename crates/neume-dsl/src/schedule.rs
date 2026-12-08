//! Schedule a parsed `Program` into concrete MIDI patterns.
//!
//! This module materialises the subset of the DSL surface that
//! resolves directly to `neume_core::Pattern<MidiEvent>` without a runtime
//! evaluator: directives that bind project-wide tempo and ticks,
//! voice declarations whose body is a mini-notation literal, and
//! the section bindings that arrange voices over bar ranges.
//!
//! Voice bodies that need an evaluator (transform application via `|>`,
//! identifier dereferences, calls, branches, ...) are surfaced via
//! [`ScheduleError::UnschedulableVoiceBody`] so callers can either
//! drive the pre-evaluated subset from here or signal back to the
//! user that an expression form falls outside this materialiser.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use neume_cat::instances::sieve::Sieve;
use neume_core::ticks::{Meter, Ticks};
use neume_core::{
    CycleForm, Event, MidiEvent, Pattern, PitchBendEvent, PitchBendRange,
    PitchGestureApproximation, PitchGestureEvidence, PitchGestureTarget, PitchRangeOverflow,
    RhythmicContext, SignalSpec, StrokeClass, TickRange,
};
use neume_pattern_transform::StrokeBinding;
use neume_pattern_transform::registry::{PatternTransformArg, PatternTransformContext};
use neume_solve::{
    AnytimeError, AnytimeHandle, AnytimeSolver, ConstraintId, ConstraintInstance, Dom, Edit,
    ElaborationRule, ElaborationRuleId, ElaborationRuleRegistry, FieldKind, InterfaceBindingId,
    InterfaceBindingRegistry, LevelSpec, PatternTemplate, PostError, RefinementProblem, ScoreCsp,
    ShapeEnum, Slot, SlotValue, TemplateSource, VarId, VarSpec, VoiceTemplate,
    solve_first_chain_from_domains, to_hierarchy,
};
use neume_stoch::{MarkovChain, Mass, SeedLabel, SeedPath, Smoothing, StochKernel};
use thiserror::Error;

use crate::ast::{
    BarRange, Expr, Program, SectionUnit, SolveChainLevel, SolveChainTemplate, SolveHole, Span,
    Stmt, TempoCurve, TempoKind,
};
use crate::bus_projection::{BusProjectionError, ResolvedBus, resolve_buses, stage_call};
use crate::mini::{MiniDegrees, MiniError, MiniOptions, parse_mini, parse_mini_with_degrees};
use crate::schedule_boundary::{
    PreparedMaterializations, ScheduledMaterialization, StructuralRealizationBoundary,
};

const DISTRIBUTION_WEIGHT_GRID: f64 = (1_u64 << 32) as f64;
const ORNAMENT_POSITIONAL_NAMES: &[&str] = &["depth", "rate"];
const ORNAMENT_GESTURE_SAMPLES: u16 = 32;
const PROBABILITY_WEIGHT_GRID: u64 = 1_u64 << 32;
const SIGNAL_CYCLE_TICKS: Ticks = 1_000_000;
const TEMPER_BETA_SCALE: u64 = 1_000_000;

/// Translate a DSL [`Expr`] argument to a [`neume_pattern_transform::PatternTransformArg`] for the
/// registry dispatcher. Returns `PatternTransformArg::Expr` (encoding the expression's
/// form tag) for shapes that don't fit the typed variants; the receiving
/// transform may inspect this and either accept or error.
fn expr_to_transform_arg(e: &Expr) -> PatternTransformArg {
    match e {
        Expr::Number {
            value, is_float, ..
        } => {
            if *is_float || value.fract() != 0.0 {
                PatternTransformArg::Float(*value)
            } else {
                PatternTransformArg::Int(*value as i32)
            }
        }
        Expr::StringLit { value } => PatternTransformArg::Str(value.clone()),
        Expr::Symbol { name } | Expr::Identifier { name, .. } => {
            PatternTransformArg::Symbol(name.clone())
        }
        Expr::ListExpr { items } => {
            PatternTransformArg::List(items.iter().map(expr_to_transform_arg).collect())
        }
        Expr::TupleExpr { items } => {
            PatternTransformArg::Tuple(items.iter().map(expr_to_transform_arg).collect())
        }
        _ => {
            // Constant-fold arithmetic and unary-minus expressions where
            // possible (the historical `eval_numeric_const` behaviour).
            if let Some(v) = eval_numeric_const(e) {
                if v.fract() == 0.0 && v.abs() < f64::from(i32::MAX) {
                    PatternTransformArg::Int(v as i32)
                } else {
                    PatternTransformArg::Float(v)
                }
            } else {
                PatternTransformArg::Expr(expr_form_tag(e).to_owned())
            }
        }
    }
}

fn transform_args_field(args: &[Expr]) -> Option<&str> {
    match args.first() {
        Some(Expr::Symbol { name } | Expr::Identifier { name, .. }) => Some(name),
        _ => None,
    }
}

fn symbol_argument(args: &[Expr], index: usize) -> Option<&str> {
    match args.get(index) {
        Some(Expr::Symbol { name } | Expr::Identifier { name, .. }) => Some(name),
        _ => None,
    }
}

fn named_argument<'a>(kwargs: &'a [crate::ast::KwArg], name: &str) -> Option<&'a Expr> {
    kwargs
        .iter()
        .find(|argument| argument.key == name)
        .map(|argument| &argument.value)
}

fn contains_modal_degree(expr: &Expr, selectors: &crate::eval::Env) -> bool {
    let prepared = prepared_score_term(expr, selectors);
    let expr = prepared.as_deref().unwrap_or(expr);
    match expr {
        Expr::MiniString { source } => source
            .split(|character: char| {
                character.is_whitespace() || matches!(character, '[' | ']' | ',' | '<' | '>')
            })
            .any(|token| token.starts_with('^')),
        Expr::Pipe { left, right, .. }
        | Expr::Compose { left, right }
        | Expr::Stack { left, right }
        | Expr::BinOp { left, right, .. } => {
            contains_modal_degree(left, selectors) || contains_modal_degree(right, selectors)
        }
        Expr::Unary { operand, .. } => contains_modal_degree(operand, selectors),
        Expr::Call { args, kwargs, .. } => args
            .iter()
            .chain(kwargs.iter().map(|arg| &arg.value))
            .any(|child| contains_modal_degree(child, selectors)),
        Expr::ListExpr { items } | Expr::TupleExpr { items } => items
            .iter()
            .any(|child| contains_modal_degree(child, selectors)),
        _ => false,
    }
}

fn punctuation_stroke_pitch(stroke: &str) -> Option<u8> {
    crate::mini::drum_pitch(stroke).or_else(|| {
        Some(match stroke {
            "dha" | "dum" => 36,
            "dhin" => 35,
            "na" => 38,
            "tin" | "tak" | "tek" => 42,
            "ta" => 39,
            "gankogui" => 67,
            "claves" => 75,
            "ketuk" => 76,
            "kempul" => 52,
            "kenong" => 56,
            "gong" => 49,
            _ => return None,
        })
    })
}

/// Default tempo, in beats per minute.
pub const DEFAULT_BPM: f64 = 120.0;

/// Default pulses per quarter.
pub const DEFAULT_PPQ: u32 = 480;

/// Ticks in one bar under `meter`, scaled to `ppq`. This is the single
/// bar-length derivation the scheduler's pattern evaluator, the
/// mini-notation span, the automation span, and the export bar math all
/// consume, so that a `@meter 6/8` piece lays notes out and pads its end
/// on the same six-eighths bar. The formula is `ppq * 4 * beats_per_bar
/// / beat_unit`, which equals [`Meter::ticks_per_bar`] at the default
/// 480 PPQ and scales linearly with a `@ppq` override.
pub fn meter_bar_ticks(meter: Meter, ppq: u32) -> Ticks {
    let ticks = i128::from(ppq) * 4 * i128::from(meter.beats_per_bar.max(1))
        / i128::from(meter.beat_unit.max(1));
    ticks.clamp(1, i128::from(Ticks::MAX)) as Ticks
}

/// Resolve a schedule's `(numerator, denominator)` meter pair into a
/// [`Meter`], defaulting to 4/4 when the program declares no `@meter`.
pub fn schedule_meter(meter: Option<(u32, u32)>) -> Meter {
    meter.map_or_else(Meter::standard, |(n, d)| Meter::new(n, d))
}

fn stable_constraint_id(cue: &str, voice: &str) -> u64 {
    // FNV-1a is intentionally explicit here: cue edit ids must not depend on
    // the process-randomized state of a standard HashMap hasher.
    cue.bytes()
        .chain([0xff])
        .chain(voice.bytes())
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            hash.wrapping_mul(0x0100_0000_01b3) ^ u64::from(byte)
        })
}

fn solver_cue_command(
    cue: &str,
    body: &Expr,
    program: &Program,
) -> Result<Option<SolverCueCommand>, ScheduleError> {
    let Expr::Call { func, args, .. } = body else {
        return Ok(None);
    };
    if func != "steer" {
        return Ok(None);
    }
    let [
        Expr::Identifier { name: voice, .. },
        Expr::Call {
            func: constraint,
            args: constraint_args,
            ..
        },
    ] = args.as_slice()
    else {
        return Err(ScheduleError::Solve {
            detail: "steer expects a voice and one solver edit".to_owned(),
        });
    };
    if constraint != "max_pitch" {
        return Err(ScheduleError::Solve {
            detail: format!("unknown live solver edit `{constraint}`"),
        });
    }
    let [maximum] = constraint_args.as_slice() else {
        return Err(ScheduleError::Solve {
            detail: "max_pitch expects exactly one MIDI pitch".to_owned(),
        });
    };
    let maximum = eval_numeric_const(maximum)
        .filter(|value| value.fract() == 0.0 && (0.0..=127.0).contains(value))
        .ok_or_else(|| ScheduleError::Solve {
            detail: "max_pitch expects an integer in 0..=127".to_owned(),
        })? as u8;
    let slots = program
        .statements
        .iter()
        .find_map(|statement| match statement {
            Stmt::VoiceDecl {
                name,
                body:
                    Expr::Solve {
                        slots,
                        live: Some(_),
                        ..
                    },
                ..
            } if name == voice => Some(*slots),
            _ => None,
        })
        .ok_or_else(|| ScheduleError::Solve {
            detail: format!("steer target `{voice}` is not a live-solved voice"),
        })?;
    Ok(Some(SolverCueCommand {
        voice: voice.clone(),
        edit: SolverEditDescriptor::PostMaxPitch {
            base_id: stable_constraint_id(cue, voice),
            maximum,
            variables: (0..slots as usize).map(VarId).collect(),
        },
    }))
}

fn meter_cycle(
    groups: Vec<u32>,
    denominator: u32,
    ppq: u32,
) -> Result<CycleForm, neume_core::CycleError> {
    let pulse_ticks = Ticks::from(ppq)
        .checked_mul(4)
        .and_then(|ticks| ticks.checked_div(Ticks::from(denominator)))
        .filter(|ticks| *ticks > 0)
        .ok_or(neume_core::CycleError::ZeroPulseTicks)?;
    let labels = (0..groups.len())
        .map(|index| {
            if index == 0 {
                StrokeClass::Anchor
            } else {
                StrokeClass::Stressed
            }
        })
        .collect();
    CycleForm::new(pulse_ticks, groups, 0, labels)
}

fn standard_cycle(ppq: u32) -> CycleForm {
    meter_cycle(vec![1, 1, 1, 1], 4, ppq)
        .expect("the standard meter is valid at every positive u32 PPQ")
}

struct SolveRhythm {
    beat_ticks: Ticks,
}

impl RhythmicContext for SolveRhythm {
    fn name(&self) -> &'static str {
        "solve-grid"
    }

    fn strong_positions(&self, start_tick: Ticks, end_tick: Ticks) -> Vec<Ticks> {
        if start_tick < end_tick {
            vec![start_tick]
        } else {
            Vec::new()
        }
    }

    fn weak_positions(&self, start_tick: Ticks, end_tick: Ticks) -> Vec<Ticks> {
        let step = self.beat_ticks.max(1);
        let mut tick = start_tick.saturating_add(step);
        let mut positions = Vec::new();
        while tick < end_tick {
            positions.push(tick);
            tick = tick.saturating_add(step);
        }
        positions
    }

    fn metric_weight(&self, tick: Ticks) -> f64 {
        if tick.rem_euclid(self.beat_ticks.max(1)) == 0 {
            1.0
        } else {
            0.5
        }
    }
}

/// Cloneable, comparable source data needed to reconstruct a live solver.
///
/// Mutable worker state deliberately stays out of [`Schedule`]. A live
/// backend calls [`Self::spawn`] for each activated voice.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveSolverDescriptor {
    template: PatternTemplate,
    all_different: Option<bool>,
    plan: neume_solve::SearchPlan,
    beat_ticks: Ticks,
    commit_horizon: Ticks,
}

/// Failure while reconstructing a live solver from scheduled source data.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum LiveSolverBuildError {
    /// The scheduled template or hard constraint was invalid.
    #[error(transparent)]
    Post(#[from] PostError),
    /// The selected search plan cannot run in the anytime interpreter.
    #[error(transparent)]
    Anytime(#[from] AnytimeError),
}

impl LiveSolverDescriptor {
    /// Spawn a bounded worker and return it with its requested commit horizon.
    pub fn spawn(&self) -> Result<(AnytimeHandle, Ticks), LiveSolverBuildError> {
        let rhythm = Arc::new(SolveRhythm {
            beat_ticks: self.beat_ticks,
        });
        let mut csp = ScoreCsp::from_template_domains(&self.template, rhythm.as_ref())?;
        if let Some(pitch_classes_12) = self.all_different {
            csp.post(ConstraintInstance::AllDifferent {
                vars: (0..self.template.vars.len()).map(VarId).collect(),
                pitch_classes_12,
            })?;
        }
        let solver = AnytimeSolver::new(csp, self.plan.clone(), rhythm)?;
        Ok((solver.spawn(), self.commit_horizon))
    }

    /// Requested audible commit horizon in ticks.
    #[must_use]
    pub const fn commit_horizon(&self) -> Ticks {
        self.commit_horizon
    }
}

/// Serializable/comparable form of a cue-time solver edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolverEditDescriptor {
    /// Constrain every pitch variable in a voice to an inclusive ceiling.
    PostMaxPitch {
        /// Stable id prefix; one constraint is posted per variable.
        base_id: u64,
        /// Inclusive MIDI ceiling.
        maximum: u8,
        /// Variables belonging to the target live voice.
        variables: Vec<VarId>,
    },
}

/// One cue command directed at a live-solved voice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolverCueCommand {
    voice: String,
    edit: SolverEditDescriptor,
}

impl SolverCueCommand {
    /// Target live voice.
    #[must_use]
    pub fn voice(&self) -> &str {
        &self.voice
    }

    /// Lower this source command through the existing anytime edit algebra.
    #[must_use]
    pub fn edits(&self) -> Vec<Edit> {
        match &self.edit {
            SolverEditDescriptor::PostMaxPitch {
                base_id,
                maximum,
                variables,
            } => variables
                .iter()
                .enumerate()
                .map(|(index, variable)| {
                    Edit::Post(
                        ConstraintId(base_id.wrapping_add(index as u64)),
                        ConstraintInstance::AllowedTable {
                            vars: vec![*variable],
                            tuples: (0..=u16::from(*maximum)).map(|pitch| vec![pitch]).collect(),
                        },
                    )
                })
                .collect(),
        }
    }
}

/// Typed response to an `on cue` declaration.
#[derive(Clone, Debug, PartialEq)]
pub enum CueBody {
    /// Pre-evaluated musical event pattern.
    Pattern(Pattern<MidiEvent>),
    /// Edit directed at one live solver.
    Solver(SolverCueCommand),
    /// Multiple handlers declared for the same cue.
    Composite(Vec<CueBody>),
}

impl CueBody {
    fn merge(self, next: Self) -> Self {
        match (self, next) {
            (Self::Pattern(left), Self::Pattern(right)) => Self::Pattern(left.merge(&right)),
            (Self::Composite(mut bodies), Self::Composite(next)) => {
                bodies.extend(next);
                Self::Composite(bodies)
            }
            (Self::Composite(mut bodies), next) => {
                bodies.push(next);
                Self::Composite(bodies)
            }
            (left, Self::Composite(mut bodies)) => {
                bodies.insert(0, left);
                Self::Composite(bodies)
            }
            (left, right) => Self::Composite(vec![left, right]),
        }
    }
}

fn eval_solve_expr(
    slots: u32,
    hole: SolveHole,
    constraints: &[String],
    plan: &str,
    seed: u64,
    objective: Option<&crate::objective_solve::ObjectiveSolveSpec>,
    env: &PatternEnv<'_>,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    if !(1..=8).contains(&slots) {
        return Err(ScheduleError::Solve {
            detail: format!("slot count must be in 1..=8, got {slots}"),
        });
    }
    if let Some(name) = constraints
        .iter()
        .find(|name| name.as_str() != "all_different")
    {
        return Err(ScheduleError::Solve {
            detail: format!("unknown constraint `{name}`"),
        });
    }

    let span = Ticks::from(env.bars) * env.bar_ticks();
    let mut duration_table = Vec::new();
    let mut slot_timing = Vec::with_capacity(slots as usize);
    for index in 0..slots {
        let start = span.saturating_mul(Ticks::from(index)) / Ticks::from(slots);
        let end = span.saturating_mul(Ticks::from(index + 1)) / Ticks::from(slots);
        let duration = end.saturating_sub(start).max(1);
        let duration_index = duration_table
            .iter()
            .position(|candidate| *candidate == duration)
            .unwrap_or_else(|| {
                duration_table.push(duration);
                duration_table.len() - 1
            });
        slot_timing.push((start, duration_index as u16));
    }
    let mut voice_names = Vec::<String>::new();
    if let Some(spec) = objective {
        for term in &spec.objective.terms {
            match &term.feature {
                crate::objective_solve::ParsedFeature::Interaction {
                    left_voice,
                    right_voice,
                } => {
                    for name in [left_voice, right_voice] {
                        if !voice_names.contains(name) {
                            voice_names.push(name.clone());
                        }
                    }
                }
                crate::objective_solve::ParsedFeature::Contour { voice } => {
                    if !voice_names.contains(voice) {
                        voice_names.push(voice.clone());
                    }
                }
            }
        }
    }
    if voice_names.is_empty() {
        voice_names.push(env.voice_name.clone());
    }
    let mut variables = Vec::with_capacity(slots as usize * voice_names.len());
    let mut template_voices = Vec::with_capacity(voice_names.len());
    for (voice_index, name) in voice_names.iter().enumerate() {
        let offset = voice_index * slots as usize;
        let template_slots = slot_timing
            .iter()
            .enumerate()
            .map(|(index, (start, duration_index))| {
                Slot::new(
                    *start,
                    SlotValue::Var(VarId(offset + index)),
                    SlotValue::Fixed(*duration_index),
                    SlotValue::Fixed(100),
                )
            })
            .collect();
        variables.extend(
            (0..slots as usize).map(|index| {
                VarSpec::new(VarId(offset + index), FieldKind::Pitch, 60_u16..=71_u16)
            }),
        );
        let mut voice = VoiceTemplate::new(name.clone(), template_slots);
        voice.channel = env.channel;
        template_voices.push(voice);
    }
    let template = PatternTemplate::new(
        env.voice_name.clone(),
        template_voices,
        variables,
        duration_table,
    );
    let rhythm = SolveRhythm {
        beat_ticks: env.beat_ticks(),
    };
    let mut csp = ScoreCsp::from_template_domains(&template, &rhythm).map_err(|error| {
        ScheduleError::Solve {
            detail: error.to_string(),
        }
    })?;
    if constraints.iter().any(|name| name == "all_different") {
        for voice_index in 0..voice_names.len() {
            let offset = voice_index * slots as usize;
            csp.post(ConstraintInstance::AllDifferent {
                vars: (0..slots as usize)
                    .map(|index| VarId(offset + index))
                    .collect(),
                pitch_classes_12: matches!(hole, SolveHole::Degree),
            })
            .map_err(|error| ScheduleError::Solve {
                detail: error.to_string(),
            })?;
        }
    }
    let mut search_plan = if plan == "lex" {
        neume_solve::SearchPlan::default()
    } else {
        env.solver_plans
            .get(plan)
            .or_else(|| neume_genres::solver_plan(plan))
            .cloned()
            .ok_or_else(|| ScheduleError::Solve {
                detail: format!("unknown search plan `{plan}`"),
            })?
    };
    search_plan.seed = Some(seed);
    let assignment = if let Some(spec) = objective {
        let mut config = crate::objective_solve::ObjectiveAnalysisConfig::default();
        config.context.ppq = env.ppq;
        config.onset_window_ticks = i64::from(env.ppq);
        crate::objective_solve::optimize_score_csp(&csp, spec, &config)
            .map_err(|error| ScheduleError::Solve {
                detail: error.to_string(),
            })?
            .assignment
    } else {
        let solutions = neume_solve::Engine::new(&csp, &search_plan, &rhythm)
            .map_err(|error| ScheduleError::Solve {
                detail: error.to_string(),
            })?
            .collect::<Vec<_>>();
        solutions
            .get((seed as usize) % solutions.len().max(1))
            .cloned()
            .ok_or_else(|| ScheduleError::Solve {
                detail: "constraints are inconsistent".to_owned(),
            })?
    };
    let violations = csp.certify(&assignment);
    if !violations.is_empty() {
        return Err(ScheduleError::Solve {
            detail: format!(
                "solver returned an uncertified assignment ({} violations)",
                violations.len()
            ),
        });
    }
    Ok((csp.realize(&assignment), span))
}

#[derive(Clone, Copy)]
struct LiveSolverRequest<'a> {
    slots: u32,
    hole: SolveHole,
    constraints: &'a [String],
    plan: &'a str,
    seed: u64,
    horizon_bars: u32,
    objective: Option<&'a crate::objective_solve::ObjectiveSolveSpec>,
}

fn build_live_solver_descriptor(
    request: LiveSolverRequest<'_>,
    env: &PatternEnv<'_>,
) -> Result<LiveSolverDescriptor, ScheduleError> {
    let LiveSolverRequest {
        slots,
        hole,
        constraints,
        plan,
        seed,
        horizon_bars,
        objective,
    } = request;
    if objective.is_some() {
        return Err(ScheduleError::Solve {
            detail: "live objective retargeting must be supplied by a solver cue".to_owned(),
        });
    }
    if !(1..=8).contains(&slots) {
        return Err(ScheduleError::Solve {
            detail: format!("slot count must be in 1..=8, got {slots}"),
        });
    }
    if horizon_bars == 0 {
        return Err(ScheduleError::Solve {
            detail: "live horizon must be at least one bar".to_owned(),
        });
    }
    if let Some(name) = constraints
        .iter()
        .find(|name| name.as_str() != "all_different")
    {
        return Err(ScheduleError::Solve {
            detail: format!("unknown constraint `{name}`"),
        });
    }

    let span = Ticks::from(env.bars) * env.bar_ticks();
    let mut duration_table = Vec::new();
    let mut template_slots = Vec::with_capacity(slots as usize);
    for index in 0..slots {
        let start = span.saturating_mul(Ticks::from(index)) / Ticks::from(slots);
        let end = span.saturating_mul(Ticks::from(index + 1)) / Ticks::from(slots);
        let duration = end.saturating_sub(start).max(1);
        let duration_index = duration_table
            .iter()
            .position(|candidate| *candidate == duration)
            .unwrap_or_else(|| {
                duration_table.push(duration);
                duration_table.len() - 1
            });
        template_slots.push(Slot::new(
            start,
            SlotValue::Var(VarId(index as usize)),
            SlotValue::Fixed(duration_index as u16),
            SlotValue::Fixed(100),
        ));
    }
    let variables = (0..slots)
        .map(|index| VarSpec::new(VarId(index as usize), FieldKind::Pitch, 60_u16..=71_u16))
        .collect();
    let mut voice = VoiceTemplate::new(env.voice_name.clone(), template_slots);
    voice.channel = env.channel;
    let template = PatternTemplate::new(
        env.voice_name.clone(),
        vec![voice],
        variables,
        duration_table,
    );
    let mut search_plan = solve_search_plan(plan, env)?;
    search_plan.seed = Some(seed);
    Ok(LiveSolverDescriptor {
        template,
        all_different: constraints
            .iter()
            .any(|constraint| constraint == "all_different")
            .then_some(matches!(hole, SolveHole::Degree)),
        plan: search_plan,
        beat_ticks: env.beat_ticks(),
        commit_horizon: Ticks::from(horizon_bars) * env.bar_ticks(),
    })
}

fn solve_search_plan(
    name: &str,
    env: &PatternEnv<'_>,
) -> Result<neume_solve::SearchPlan, ScheduleError> {
    if name == "lex" {
        Ok(neume_solve::SearchPlan::default())
    } else {
        env.solver_plans
            .get(name)
            .or_else(|| neume_genres::solver_plan(name))
            .cloned()
            .ok_or_else(|| ScheduleError::Solve {
                detail: format!("unknown search plan `{name}`"),
            })
    }
}

fn solve_chain_root_template(
    level_name: &str,
    slots: u32,
    env: &PatternEnv<'_>,
    span: Ticks,
) -> Result<PatternTemplate, ScheduleError> {
    if !(1..=8).contains(&slots) {
        return Err(ScheduleError::Solve {
            detail: format!("slot count must be in 1..=8, got {slots}"),
        });
    }
    let mut duration_table = Vec::new();
    let mut template_slots = Vec::with_capacity(slots as usize);
    for index in 0..slots {
        let start = span.saturating_mul(Ticks::from(index)) / Ticks::from(slots);
        let end = span.saturating_mul(Ticks::from(index + 1)) / Ticks::from(slots);
        let duration = end.saturating_sub(start).max(1);
        let duration_index = duration_table
            .iter()
            .position(|candidate| *candidate == duration)
            .unwrap_or_else(|| {
                duration_table.push(duration);
                duration_table.len() - 1
            });
        template_slots.push(Slot::new(
            start,
            SlotValue::Var(VarId(index as usize)),
            SlotValue::Fixed(duration_index as u16),
            SlotValue::Fixed(100),
        ));
    }
    // Both surface holes realize through concrete MIDI variables here;
    // `?d` changes distinctness to pitch-class semantics while retaining the
    // shared harmonic-domain propagator, matching the flat solve path.
    let field = FieldKind::Pitch;
    let variables = (0..slots)
        .map(|index| VarSpec::new(VarId(index as usize), field, 60_u16..=71_u16))
        .collect();
    let mut voice = VoiceTemplate::new(env.voice_name.clone(), template_slots);
    voice.channel = env.channel;
    Ok(PatternTemplate::new(
        level_name,
        vec![voice],
        variables,
        duration_table,
    ))
}

fn all_different_constraint(variable_count: usize, hole: SolveHole) -> ConstraintInstance {
    ConstraintInstance::AllDifferent {
        vars: (0..variable_count).map(VarId).collect(),
        pitch_classes_12: matches!(hole, SolveHole::Degree),
    }
}

fn interface_constraint_name(constraints: &[String]) -> Result<&str, ScheduleError> {
    let interfaces = constraints
        .iter()
        .filter(|constraint| {
            matches!(constraint.as_str(), "equal" | "first_child_equal")
                || constraint.starts_with("neighbor_within(")
        })
        .collect::<Vec<_>>();
    match interfaces.as_slice() {
        [] => Ok("equal"),
        [interface] => Ok(interface.as_str()),
        _ => Err(ScheduleError::Solve {
            detail: "an elaboration level accepts exactly one interface binding".to_owned(),
        }),
    }
}

fn eval_solve_chain_expr(
    levels: &[SolveChainLevel],
    env: &PatternEnv<'_>,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    let Some(root) = levels.first() else {
        return Err(ScheduleError::Solve {
            detail: "solve chain requires at least one level".to_owned(),
        });
    };
    if levels.len() < 2 {
        return Err(ScheduleError::Solve {
            detail: "solve chain requires a root and at least one elaboration level".to_owned(),
        });
    }
    let span = Ticks::from(env.bars) * env.bar_ticks();
    let SolveChainTemplate::Slots { slots, hole } = &root.template else {
        return Err(ScheduleError::Solve {
            detail: "the first solve-chain level must declare slots".to_owned(),
        });
    };
    let root_template = solve_chain_root_template(&root.name, *slots, env, span)?;
    let root_constraints = root
        .constraints
        .iter()
        .map(|constraint| match constraint.as_str() {
            "all_different" => Ok(all_different_constraint(*slots as usize, *hole)),
            other => Err(ScheduleError::Solve {
                detail: format!("unknown root refinement constraint `{other}`"),
            }),
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut rule_registry = ElaborationRuleRegistry::with_seed_rules();
    let binding_registry = InterfaceBindingRegistry::with_seed_bindings();
    let mut specs = Vec::with_capacity(levels.len());
    specs.push(LevelSpec::new(
        TemplateSource::Explicit(root_template),
        root_constraints,
        solve_search_plan(&root.plan, env)?,
    ));

    let mut known_parent_slots = Some(*slots as usize);
    let mut current_hole = *hole;
    for (index, level) in levels.iter().enumerate().skip(1) {
        let SolveChainTemplate::ElaborateEach {
            arity_start,
            arity_end,
        } = &level.template
        else {
            return Err(ScheduleError::Solve {
                detail: format!(
                    "refinement level `{}` must elaborate its parent",
                    level.name
                ),
            });
        };
        if *arity_start == 0 || arity_start > arity_end || *arity_end > 8 {
            return Err(ScheduleError::Solve {
                detail: format!(
                    "level `{}` arity range must be ordered within 1..=8",
                    level.name
                ),
            });
        }
        let interface_name = interface_constraint_name(&level.constraints)?;
        let interface = InterfaceBindingId::new(interface_name);
        if binding_registry.get(&interface).is_none() {
            return Err(ScheduleError::Solve {
                detail: format!("unknown interface binding `{interface_name}`"),
            });
        }
        let rule_id = ElaborationRuleId::new(format!("dsl.level.{index}"));
        rule_registry.insert(
            rule_id.clone(),
            ElaborationRule::new(
                Dom::from_values(*arity_start..=*arity_end),
                interface.clone(),
            ),
        );
        let known_child_slots = known_parent_slots.and_then(|parent_slots| {
            (arity_start == arity_end)
                .then(|| parent_slots.saturating_mul(usize::from(*arity_start)))
        });
        let constraints = level
            .constraints
            .iter()
            .filter(|constraint| constraint.as_str() != interface_name)
            .map(|constraint| match constraint.as_str() {
                "all_different" => known_child_slots
                    .map(|child_slots| all_different_constraint(child_slots, current_hole))
                    .ok_or_else(|| ScheduleError::Solve {
                        detail: format!(
                            "level `{}` uses all_different with variable arity; split it into fixed-arity levels",
                            level.name
                        ),
                    }),
                other => Err(ScheduleError::Solve {
                    detail: format!(
                        "unknown flat constraint `{other}` on refinement level `{}`",
                        level.name
                    ),
                }),
            })
            .collect::<Result<Vec<_>, _>>()?;
        specs.push(LevelSpec::new(
            TemplateSource::Elaborate {
                shapes: ShapeEnum::new(usize::from(arity_end.saturating_sub(1))),
                per_parent_slot: rule_id,
            },
            constraints,
            solve_search_plan(&level.plan, env)?,
        ));
        known_parent_slots = known_child_slots;
        current_hole = SolveHole::Pitch;
    }

    let rhythm = SolveRhythm {
        beat_ticks: env.beat_ticks(),
    };
    let problem = RefinementProblem { levels: specs };
    // The existing ShapeEnum carrier orders the largest admissible
    // elaboration first while retaining every structural alternative as a
    // searched branch.
    let chain =
        solve_first_chain_from_domains(&problem, &rhythm, &binding_registry, &rule_registry)
            .map_err(|error| ScheduleError::Solve {
                detail: error.to_string(),
            })?;
    let hierarchy = to_hierarchy(&chain);
    Ok((
        Pattern::from_events(neume_hierarchy::events(&hierarchy), env.voice_name.clone()),
        span,
    ))
}

fn rescale_cycle(
    cycle: &CycleForm,
    old_ppq: u32,
    new_ppq: u32,
) -> Result<CycleForm, neume_core::CycleError> {
    let pulse_ticks = cycle
        .pulse_ticks()
        .checked_mul(Ticks::from(new_ppq))
        .and_then(|ticks| ticks.checked_div(Ticks::from(old_ppq)))
        .filter(|ticks| *ticks > 0)
        .ok_or(neume_core::CycleError::ZeroPulseTicks)?;
    CycleForm::new(
        pulse_ticks,
        cycle.groups().to_vec(),
        cycle.anchor(),
        cycle.group_labels().to_vec(),
    )
}

/// One materialised `automate :curve from FROM to TO over SPAN UNIT`
/// expression. `points` is the sampled CC stream the launcher fires
/// when the owning voice's clip fires.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AutomationPlan {
    /// Curve identifier from the source (`:linear`, `:exp`, ...).
    pub curve: String,
    /// Starting value (0..=127 after clamping).
    pub from: f64,
    /// Ending value (0..=127 after clamping).
    pub to: f64,
    /// Total span in ticks.
    pub span_ticks: Ticks,
    /// Sample points the launcher fires. `(tick_offset, value)`.
    pub points: Vec<(Ticks, u8)>,
    /// CC number (default 1 = mod wheel).
    pub cc: u8,
}

/// One `mod name = lfo freq=F shape=S depth=D` declaration, evaluated.
/// The live runtime samples the LFO once per audio block and emits
/// CC events at the configured CC.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModulationPlan {
    /// LFO frequency in Hz.
    pub freq_hz: f64,
    /// Validated waveform spelling retained for inspection surfaces.
    pub shape: String,
    /// Closed signal expression used by live and offline sampling.
    pub signal: SignalSpec,
    /// Modulation depth `[0.0, 1.0]`; scales the LFO's amplitude.
    pub depth: f64,
    /// Target CC number (default `1` = mod wheel).
    pub cc: u8,
    /// MIDI channel `0..=15` (default `0`).
    pub channel: u8,
}

impl ModulationPlan {
    /// Sample this LFO at `t_seconds` and return the 0..=127 CC value
    /// it drives. This is the single waveform-and-scaling implementation
    /// the live runtime and the offline MIDI exporter both call, so a
    /// `mod name = lfo ...` declaration renders the same curve whether it
    /// plays live or writes to a file. `phase` runs `[0, 1)` per period;
    /// the depth scales the bipolar waveform before it is folded into the
    /// unipolar `[0, 1]` CC range and quantised to 7 bits.
    #[must_use]
    pub fn sample_cc(&self, t_seconds: f64) -> u8 {
        const SIGNAL_CYCLE_TICKS: Ticks = 1_000_000;
        let tick = (t_seconds.max(0.0) * self.freq_hz * SIGNAL_CYCLE_TICKS as f64).floor();
        let raw = self.signal.sample(tick.min(Ticks::MAX as f64) as Ticks);
        let v = ((raw * self.depth) * 0.5 + 0.5).clamp(0.0, 1.0);
        (v * 127.0).round() as u8
    }
}

/// Outgoing ramp from a [`TempoPoint`]. When present, BPM interpolates
/// from the owning point's `bpm` at its `at_tick` to `target_bpm` at
/// `target_tick` under `curve`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TempoRamp {
    /// Tick at which the ramp completes.
    pub target_tick: Ticks,
    /// BPM at `target_tick`.
    pub target_bpm: f64,
    /// Curve identifier (`hold`, `linear`, `ease-in`, `ease-out`,
    /// `ease-in-out`).
    pub curve: String,
}

/// One control point on a schedule's tempo timeline. Materialised from
/// `@tempo` / `tempo at bar ...` statements. The timeline is
/// chronological and always seeded with `(0, sched.bpm, None)` so a
/// program that only uses ramp directives still has a defined starting
/// BPM. The live [`crate`] and the offline MIDI exporter both derive
/// their tempo maps from this single timeline.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TempoPoint {
    /// Absolute tick at which this BPM applies.
    pub at_tick: Ticks,
    /// BPM value at `at_tick`.
    pub bpm: f64,
    /// Outgoing ramp, when this point opens a tempo automation segment.
    pub ramp: Option<TempoRamp>,
}

/// A scheduled section: which voices play across which bars under
/// which strategy and scene.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionPlan {
    /// Section identifier.
    pub name: String,
    /// Time-unit of the range; `None` for `free`.
    pub unit: SectionUnit,
    /// `[start, end)` range in the chosen unit; `None` for `free`.
    pub range: Option<BarRange>,
    /// Voice clause: explicit list, `all`, or absent.
    pub voices: crate::ast::SectionVoices,
    /// Strategy identifier (empty when omitted).
    pub strategy: String,
    /// Scene identifier (empty when omitted).
    pub scene: String,
    /// Intensity value (1.0 = default; multiplied into clip
    /// velocities at launch time). `None` when the source did not
    /// include an `intensity ...` clause.
    pub intensity: Option<f64>,
    /// `theory <axis> : <recipe>` override, when present. The axis
    /// identifier and the resolved recipe name are stored verbatim
    /// so downstream tooling can rebind theory state at section
    /// boundaries.
    pub theory_override: Option<(String, String)>,
    /// Per-section click-track override. `Some(true)` forces the click
    /// on for this section, `Some(false)` forces it off, `None`
    /// follows the global `@click` default.
    pub click: Option<bool>,
}

/// Number of values in a seven-bit MIDI control or remembered route state.
pub const MIDI_CC_VALUES: usize = 128;
/// Flat table size for (output, next state) pairs indexed by state and input.
pub const MIDI_CC_TRANSITION_BYTES: usize = MIDI_CC_VALUES * MIDI_CC_VALUES * 2;

/// A fully-resolved schedule for a parsed program.
#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    /// Tempo in BPM, from `@bpm` or [`DEFAULT_BPM`].
    pub bpm: f64,
    /// Pulses per quarter, from `@ppq` or [`DEFAULT_PPQ`].
    pub ppq: u32,
    /// Voice name -> rendered `Pattern<MidiEvent>`.
    pub voices: BTreeMap<String, Pattern<MidiEvent>>,
    /// Resolved targets and processing for each declared bus.
    pub buses: BTreeMap<String, ResolvedBus>,
    /// Checked function name to its precomputed seven-bit MIDI CC values.
    pub midi_cc_maps: BTreeMap<String, [u8; 128]>,
    /// Checked stateful mappings in state-major, then input-major order.
    pub midi_cc_transitions: BTreeMap<String, Arc<[u8]>>,
    /// Reusable typed performance macros prepared against this score.
    pub performance_macros: BTreeMap<String, Arc<crate::PerformanceMacroTable>>,
    /// Typed structural binding -> immutable validated materialization plan.
    ///
    /// The same plan supplies the pattern binding consumed above and remains
    /// available to playback, export, offline render, and highlighting.
    pub materializations: BTreeMap<String, ScheduledMaterialization>,
    /// Voice name -> tuning-aware ornament pitch-bend stream.
    ///
    /// Keeping the existing [`PitchBendEvent`] carrier separate from note
    /// patterns lets MIDI and live backends interleave both streams without
    /// inventing an ornament-specific runtime event.
    pub pitch_bends: BTreeMap<String, Pattern<PitchBendEvent>>,
    /// Voice name -> stable evidence for each target-specific ornament pitch
    /// realization.
    pub pitch_gesture_evidence: BTreeMap<String, Vec<PitchGestureEvidence>>,
    /// Section plans in source order.
    pub sections: Vec<SectionPlan>,
    /// `@key 'C minor'` (free-form string). Empty when absent.
    pub key: String,
    /// `@scale 'dorian'`. Empty when absent.
    pub scale: String,
    /// `@tuning '24edo'`. `None` restores ordinary MIDI 12-EDO.
    pub tuning: Option<String>,
    /// `@meter 4/4` parsed as `(beats_per_bar, beat_unit)`. `None`
    /// when absent.
    pub meter: Option<(u32, u32)>,
    /// Pointed, grouped cycle active for every bar-denominated
    /// scheduler and downstream operation.
    pub cycle: CycleForm,
    /// `@swing 0.12`. `None` when absent.
    pub swing: Option<f64>,
    /// Chronological tempo timeline, materialised from `@tempo` /
    /// `tempo at bar ...` statements. Always seeded with a
    /// `(0, bpm, None)` point. Both the live `SessionTempoMap` and the
    /// offline MIDI tempo metas derive from this one timeline.
    pub tempo: Vec<TempoPoint>,
    /// `@root 'A2'`. Empty when absent.
    pub root: String,
    /// `on cue 'name': body` handlers, including live-solver edits.
    pub cues: BTreeMap<String, CueBody>,
    /// Voice name -> cloneable data for an activated anytime solver.
    pub live_solvers: BTreeMap<String, LiveSolverDescriptor>,
    /// `cue 'name' = trigger_expr` declarations. The pattern is the
    /// pre-evaluated trigger pattern; the live runtime fires the
    /// matching `on cue 'name'` handler whenever the trigger emits
    /// an event. Tooling that does not wish to auto-fire can ignore
    /// this map and continue to call `LiveRuntime::fire_cue`
    /// directly.
    pub cue_triggers: BTreeMap<String, Pattern<MidiEvent>>,
    /// Per-voice automation plans materialised from `Expr::Automate`
    /// inside voice bodies. Keyed by voice name. Each plan is a CC
    /// stream that the launcher converts to `SchedEvent::Cc` events
    /// when the voice's clip fires.
    pub automations: BTreeMap<String, AutomationPlan>,
    /// `mod name = lfo ...` modulation plans. Each entry is a named
    /// LFO source that the live runtime samples once per audio block
    /// and converts to `SchedEvent::Cc` events on the configured
    /// channel/CC.
    pub modulations: BTreeMap<String, ModulationPlan>,
    /// Coordinated transition evidence retaining one identity across tempo,
    /// density, role participation, punctuation, leadership, and provenance.
    pub structural_transitions: Vec<neume_pattern_transform::StructuralTransitionEvidence>,
    /// `@title 'Quartet in C'`. Empty when absent. File metadata only;
    /// downstream renderers expose this as the rendered work's title.
    pub title: String,
    /// `@composer 'J. S. Bach'`. Empty when absent.
    pub composer: String,
    /// `@album 'Inventions and Sinfonias'`. Empty when absent.
    pub album: String,
}

/// One transform invocation observed while materialising a schedule.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TransformApplicationTrace {
    /// Voice whose pattern was transformed.
    pub voice: String,
    /// Registry or source-defined transform name.
    pub transform: String,
    /// Canonical source forms of the supplied arguments.
    pub args: Vec<String>,
    /// Explicit effective seed, when the invocation supplies one.
    pub seed: Option<u64>,
}

/// One schema colimit checked for a module with multiple parents.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SchemaColimitTrace {
    /// Parent modules in source order.
    pub inputs: Vec<String>,
    /// Conflict policy, when one is explicitly selected.
    pub policy: Option<String>,
}

/// Deterministic semantic decisions made during scheduling.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RenderTrace {
    /// PatternTransform applications in voice and pipe evaluation order.
    pub transform_applications: Vec<TransformApplicationTrace>,
    /// Module-schema colimits in source order.
    pub schema_colimits: Vec<SchemaColimitTrace>,
}

/// A materialised schedule paired with its semantic render trace.
#[derive(Clone, Debug, PartialEq)]
pub struct TracedSchedule {
    /// Concrete schedule.
    pub schedule: Schedule,
    /// Decisions that produced the schedule.
    pub trace: RenderTrace,
}

/// Errors raised by [`schedule`].
#[derive(Debug, Error)]
pub enum ScheduleError {
    /// A declared bus reference or pipeline could not be resolved.
    #[error(transparent)]
    BusProjection(BusProjectionError),
    /// Internal consistency violation in the Term/Handler pipeline.
    /// Surfaces when the canonical `schedule` wrapper observes an
    /// invariant break in [`crate::handlers::DslSchedHandler`].
    #[error("schedule: internal pipeline error: {detail}")]
    Internal {
        /// Human-readable description of the broken invariant.
        detail: String,
    },
    /// Typed elaboration failed before any realization or pattern scheduling.
    #[error("typed elaboration failed: {summary}")]
    Elaboration {
        /// Stable source-ordered diagnostic summary.
        summary: String,
        /// Original structured, domain-aware diagnostics.
        diagnostics: Vec<crate::elaborate::CompileDiagnostic>,
    },
    /// The injected realization boundary rejected the typed program.
    #[error("structural realization failed: {detail}")]
    StructuralRealization {
        /// Domain-aware realizer/materializer diagnostic.
        detail: Box<str>,
    },
    /// A required typed structural binding had no validated plan.
    #[error("typed structural binding `{binding}` was not materialized")]
    MissingMaterialization {
        /// Source binding requiring realization.
        binding: String,
    },
    /// The realization boundary returned the same binding more than once.
    #[error("typed structural binding `{binding}` was materialized more than once")]
    DuplicateMaterializedBinding {
        /// Duplicate source binding.
        binding: String,
    },
    /// The realization boundary returned a plan for no elaborated definition.
    #[error("materialization references unknown typed binding `{binding}`")]
    UnknownMaterializedBinding {
        /// Unknown source binding.
        binding: String,
    },
    /// A voice body is not a mini-notation literal.
    #[error("voice `{voice}` has an unschedulable body: {form}")]
    UnschedulableVoiceBody {
        /// Voice name.
        voice: String,
        /// Short form-tag of the body (e.g. `pipe`, `ident`, `call`).
        form: &'static str,
    },
    /// A score-time selector could not choose a pattern.
    #[error("voice `{voice}`: {source}")]
    PatternSelection {
        /// Voice or binding being prepared.
        voice: String,
        /// Selector error, including the offending expression when available.
        #[source]
        source: crate::eval::EvalError,
    },
    /// A mini-notation literal failed to parse.
    #[error("voice `{voice}`: {source}")]
    Mini {
        /// Voice name.
        voice: String,
        /// Inner mini-parser error.
        #[source]
        source: MiniError,
    },
    /// A `@bpm` directive carried something other than a positive number.
    #[error("`@bpm` requires a positive number, got {got}")]
    BadBpm {
        /// Best-effort string rendering of the offending value.
        got: String,
    },
    /// A generic structural transition profile or its role bindings failed.
    #[error("structural transition `{profile}` failed: {detail}")]
    StructuralTransition {
        /// Stable profile identity.
        profile: String,
        /// Profile resolution, binding, or realization diagnostic.
        detail: String,
    },
    /// A `@ppq` directive carried something other than a positive integer.
    #[error("`@ppq` requires a positive integer, got {got}")]
    BadPpq {
        /// Best-effort string rendering of the offending value.
        got: String,
    },
    /// An `@seed` directive carried something other than a non-negative integer.
    #[error("`@seed` requires a non-negative integer, got {got}")]
    BadSeed {
        /// Best-effort rendering of the invalid expression.
        got: String,
    },
    /// An `@meter` expression did not form a positive representable cycle.
    #[error("`@meter` requires a positive representable meter, got {got}")]
    BadMeter {
        /// Best-effort rendering of the invalid expression.
        got: String,
    },
    /// An `@tuning` directive did not name a registered tuning table.
    #[error("unknown tuning `{name}`")]
    UnknownTuning {
        /// Name as written in the directive.
        name: String,
        /// Exact directive source range when available.
        span: Option<Span>,
    },
    /// An `@scale` directive did not name a registered modal frame or recipe.
    #[error("unknown modal frame or scale recipe `{name}`")]
    UnknownScale {
        /// Name as written in the directive.
        name: String,
        /// Exact directive source range when available.
        span: Option<Span>,
    },
    /// A voice or `let` body referenced a name that was not bound.
    #[error("unknown pattern binding `{name}`")]
    UnknownBinding {
        /// The referenced name.
        name: String,
        /// Exact source range of the reference, when it came from parsed input.
        span: Option<Span>,
    },
    /// A pipe operator's right-hand side was not a known transform function.
    #[error("unknown transform `{name}`")]
    UnknownTransform {
        /// The transform function name.
        name: String,
        /// Exact source range of the transform expression, when available.
        span: Option<Span>,
    },
    /// A registered one-way pattern transform raised an error during application.
    #[error("transform `{transform}`: {detail}")]
    PatternTransformError {
        /// The transform name.
        transform: String,
        /// Renderable detail string from [`neume_pattern_transform::PatternTransformError`].
        detail: String,
        /// Exact source range of the transform expression, when available.
        span: Option<Span>,
    },
    /// A call expression referenced an unknown pattern function.
    #[error("unknown pattern function `{name}`")]
    UnknownFunction {
        /// The function name.
        name: String,
        /// Exact source range of the call expression, when available.
        span: Option<Span>,
    },
    /// A function received an argument it could not interpret.
    #[error("`{func}` expected {expected}, got {got}")]
    BadArg {
        /// Function name.
        func: String,
        /// Expected description (e.g. `"integer"`).
        expected: &'static str,
        /// Best-effort string rendering of the offending value.
        got: String,
    },
    /// A finite-distribution expression could not be constructed or evaluated.
    #[error("distribution `{op}` failed: {detail}")]
    Distribution {
        /// Distribution operation or binding name.
        op: String,
        /// Evaluator or exact-mass failure.
        detail: String,
        /// Exact distribution expression source range, when available.
        span: Option<Span>,
    },
    /// A Markov declaration or realization was invalid.
    #[error("markov `{name}` failed: {detail}")]
    Markov {
        /// Chain binding or operation name.
        name: String,
        /// Checked kernel diagnostic.
        detail: String,
        /// Exact source range, when available.
        span: Option<Span>,
    },
    /// A residue-class sieve expression or interpretation was invalid.
    #[error("sieve `{op}` failed: {detail}")]
    Sieve {
        /// Sieve binding or interpretation name.
        op: String,
        /// Checked construction or evaluation diagnostic.
        detail: String,
        /// Exact source range, when available.
        span: Option<Span>,
    },
    /// A finite-domain score template could not be solved or certified.
    #[error("solve expression failed: {detail}")]
    Solve {
        /// Template, constraint, search, or certification diagnostic.
        detail: String,
    },
    /// A recipe-backed generalized-interval walk could not be constructed.
    #[error("GIS walk `{walk}` failed: {detail}")]
    GisWalk {
        /// Source-level walk label.
        walk: String,
        /// Recipe resolution, boundary, or realization diagnostic.
        detail: String,
    },
    /// A modulation declaration names an unsupported signal shape.
    #[error("modulation `{name}` failed: {detail}")]
    InvalidModulation {
        /// Modulation binding name.
        name: String,
        /// Invalid signal description.
        detail: String,
    },
    /// A `theory axis : recipe` declaration named a recipe that is
    /// not in any known registry.
    #[error("`theory {axis} : {recipe}`: recipe not found in any registry")]
    UnknownRecipe {
        /// Axis name from the source.
        axis: String,
        /// Recipe name as written in the source.
        recipe: String,
        /// Exact source range of the recipe expression, when available.
        span: Option<Span>,
    },
    /// `panproto_gat::colimit_by_name` reported the module pushout
    /// could not be computed.
    #[error("module `{module}` pushout failed: {message}")]
    ModulePushoutFailed {
        /// Child module name.
        module: String,
        /// Inner panproto error description.
        message: String,
    },
    /// `panproto_gat::check_model` reported a violation in the
    /// program's theory.
    #[error("theory check failed: {message}")]
    TheoryCheckFailed {
        /// Inner panproto error description.
        message: String,
    },
    /// A `module NAME(params) ...` declared a non-empty parameter
    /// list. Parametric instantiation is not part of the schedule
    /// layer, so a parametric module cannot be lifted into the host
    /// scope without silently discarding its parameters.
    #[error("module `{module}` declares parameters that cannot be instantiated")]
    ParametricModule {
        /// The parametric module's name.
        module: String,
    },
    /// A long-form one-way rewrite failed a structural declaration check.
    #[error("transform `{name}` failed `{check}`: {message}")]
    InvalidTransformDeclaration {
        /// Pattern transform name.
        name: String,
        /// Stable structural check name.
        check: &'static str,
        /// Human-readable description of the failure.
        message: String,
    },
}

/// Environment threaded through the pattern evaluator. Holds every
/// `let`-bound pattern that earlier statements have introduced plus
/// the current bar / ppq / channel context.
#[derive(Clone)]
struct PatternEnv<'a> {
    bindings: &'a BTreeMap<String, (Pattern<MidiEvent>, Ticks)>,
    selectors: crate::eval::Env,
    scan_steps: Option<&'a Cell<u64>>,
    /// Registry used for built-in and extension-provided transform dispatch.
    registry: &'a neume_pattern_transform::registry::PatternTransformRegistry,
    /// Ordered semantic trace shared by nested evaluators.
    transform_trace: &'a RefCell<Vec<TransformApplicationTrace>>,
    /// Pitch bends emitted by tuning-aware ornament transforms.
    pitch_bends: &'a RefCell<BTreeMap<String, Pattern<PitchBendEvent>>>,
    /// Auditable evidence paired with `pitch_bends`.
    pitch_gesture_evidence: &'a RefCell<BTreeMap<String, Vec<PitchGestureEvidence>>>,
    /// Exact finite distributions introduced by earlier `let` declarations.
    distributions: &'a BTreeMap<String, Mass<i64>>,
    /// Named sequential stochastic processes introduced by `markov`.
    markov_chains: &'a BTreeMap<String, MarkovChain<u8>>,
    /// Named residue-class Boolean expressions.
    sieves: &'a BTreeMap<String, Sieve>,
    /// User-defined transforms registered by `transform name = expr`. The
    /// expression's body is evaluated when the user pipes a pattern
    /// through the transform: `pat |> my_transform` rebinds the pattern to a
    /// reserved identifier `__in__` and evaluates the body.
    transform_env: &'a BTreeMap<String, Expr>,
    /// Long-form transform rule tables. Each entry maps a transform name to
    /// its `(lhs, rhs)` rewrite rules. `apply_transform` rewrites pitch
    /// atoms by source equivalence when a piped pattern matches one
    /// of the rules.
    long_transforms: &'a BTreeMap<String, Vec<(Expr, Expr)>>,
    /// Search plans declared earlier in the program.
    solver_plans: &'a BTreeMap<String, neume_solve::SearchPlan>,
    /// Global key text available as an explicit pitch origin for generators.
    key: &'a str,
    /// Active modal-frame or scale registry name.
    scale: &'a str,
    /// Global root text available as an explicit pitch origin for generators.
    root: &'a str,
    /// Active global tuning name. `None` means canonical 12-EDO.
    tuning: Option<&'a str>,
    bpm: f64,
    bars: u32,
    ppq: u32,
    /// Pointed, grouped cycle in force for the current pattern.
    cycle: CycleForm,
    channel: u8,
    voice_name: String,
    /// Piece and voice seed prefix.
    seed_path: SeedPath,
    /// Source-order coordinates for every call or weighted draw in this body.
    seed_sites: &'a [u32],
    /// Fallback occurrence index for ASTs without source spans.
    ///
    /// Indices are stable until a stochastic site is inserted before this
    /// one. Use an explicit label for edit-stable identity.
    seed_occurrence: &'a Cell<u64>,
}

impl PatternEnv<'_> {
    fn selection_error(&self, source: crate::eval::EvalError) -> ScheduleError {
        ScheduleError::PatternSelection {
            voice: self.voice_name.clone(),
            source,
        }
    }

    fn bar_ticks(&self) -> Ticks {
        self.cycle.cycle_ticks()
    }

    fn beat_ticks(&self) -> Ticks {
        Ticks::from(self.ppq)
    }

    fn draw_path(&self, category: &str, label: Option<&str>, span: Option<Span>) -> SeedPath {
        let occurrence = span.filter(|span| !span.is_empty()).map_or_else(
            || {
                let occurrence = self.seed_occurrence.get();
                self.seed_occurrence.set(occurrence.saturating_add(1));
                occurrence
            },
            |span| {
                self.seed_sites
                    .iter()
                    .position(|start| *start == span.start)
                    .map_or(u64::from(span.start), |index| index as u64)
            },
        );
        let site = label.map_or(SeedLabel::Index(occurrence), |name| {
            SeedLabel::Name(name.to_owned())
        });
        self.seed_path
            .child(SeedLabel::Name(category.to_owned()))
            .child(site)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OrderedPitch(i64);

#[derive(Clone, Debug, PartialEq, Eq)]
struct SignedPitchStep(i64);

impl neume_cat::Group for SignedPitchStep {
    fn identity() -> Self {
        Self(0)
    }

    fn op(&self, other: &Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    fn inverse(&self) -> Self {
        Self(self.0.saturating_neg())
    }

    fn to_value(&self) -> panproto_gat::ModelValue {
        panproto_gat::ModelValue::Int(self.0)
    }

    fn from_value(value: &panproto_gat::ModelValue) -> Result<Self, String> {
        match value {
            panproto_gat::ModelValue::Int(value) => Ok(Self(*value)),
            other => Err(format!("expected signed pitch interval, got {other:?}")),
        }
    }
}

impl neume_cat::GroupAction<SignedPitchStep> for OrderedPitch {
    fn act(&self, step: &SignedPitchStep) -> Self {
        Self(self.0.saturating_add(step.0))
    }
}

impl neume_cat::Gis for OrderedPitch {
    type G = SignedPitchStep;

    fn interval(left: &Self, right: &Self) -> Self::G {
        SignedPitchStep(right.0.saturating_sub(left.0))
    }
}

fn reflect_ordered_pitch(
    candidate: &OrderedPitch,
    lo: &OrderedPitch,
    hi: &OrderedPitch,
) -> OrderedPitch {
    let width = hi.0.saturating_sub(lo.0);
    if width <= 0 {
        return lo.clone();
    }
    let period = width.saturating_mul(2);
    let offset = candidate.0.saturating_sub(lo.0).rem_euclid(period);
    OrderedPitch(
        lo.0 + if offset <= width {
            offset
        } else {
            period - offset
        },
    )
}

fn clamp_ordered_pitch(
    candidate: &OrderedPitch,
    lo: &OrderedPitch,
    hi: &OrderedPitch,
) -> OrderedPitch {
    OrderedPitch(candidate.0.clamp(lo.0, hi.0))
}

fn eval_gis_walk_expr(
    name: &str,
    space: &str,
    start: &crate::ast::GisWalkValue,
    steps: &[(crate::ast::GisWalkValue, u64)],
    boundary: Option<crate::ast::GisWalkBoundary>,
    every: (u32, u32),
    env: &PatternEnv<'_>,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    let (numerator, denominator) = every;
    if numerator == 0 || denominator == 0 {
        return Err(ScheduleError::GisWalk {
            walk: name.to_owned(),
            detail: "every duration must be a positive fraction".to_owned(),
        });
    }
    let step_ticks = Ticks::from(env.ppq)
        .saturating_mul(4)
        .saturating_mul(Ticks::from(numerator))
        / Ticks::from(denominator);
    if step_ticks <= 0 {
        return Err(ScheduleError::GisWalk {
            walk: name.to_owned(),
            detail: "every duration is shorter than one scheduler tick".to_owned(),
        });
    }
    let free_abelian_rank = match space {
        "ji_3_limit" => Some(2),
        "ji_5_limit" => Some(3),
        _ => None,
    };
    if let Some(rank) = free_abelian_rank {
        if boundary.is_some() {
            return Err(ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail:
                    "coordinate-valued free-abelian walks cannot use scalar bounds; omit `bounds`"
                        .to_owned(),
            });
        }
        let crate::ast::GisWalkValue::Coordinates(start) = start else {
            return Err(ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail: format!(
                    "recipe `{space}` requires a {rank}-coordinate list start, not a scalar"
                ),
            });
        };
        if start.len() != rank
            || steps.iter().any(|(step, _)| {
                !matches!(step, crate::ast::GisWalkValue::Coordinates(values) if values.len() == rank)
            })
        {
            return Err(ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail: format!(
                    "recipe `{space}` requires {rank}-coordinate list starts and step keys"
                ),
            });
        }
        let walk = neume_recipe::resolve_gis_walk(
            space,
            panproto_gat::ModelValue::List(
                start
                    .iter()
                    .copied()
                    .map(panproto_gat::ModelValue::Int)
                    .collect(),
            ),
            steps.iter().map(|(step, weight)| {
                let crate::ast::GisWalkValue::Coordinates(values) = step else {
                    unreachable!("coordinate shape validated above");
                };
                (
                    *weight,
                    panproto_gat::ModelValue::List(
                        values
                            .iter()
                            .copied()
                            .map(panproto_gat::ModelValue::Int)
                            .collect(),
                    ),
                )
            }),
            neume_stoch::DynBoundary::Free,
        )
        .map_err(|error| ScheduleError::GisWalk {
            walk: name.to_owned(),
            detail: error.to_string(),
        })?;
        let span = Ticks::from(env.bars) * env.bar_ticks();
        let event_count = usize::try_from((span / step_ticks).max(1)).unwrap_or(usize::MAX);
        let trajectory = walk
            .trajectory(
                event_count.saturating_sub(1),
                &env.seed_path.child(SeedLabel::Name(name.to_owned())),
            )
            .map_err(|error| ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail: error.to_string(),
            })?;
        let basis = if rank == 2 {
            &[12.0_f64, 12.0 * 3.0_f64.log2()][..]
        } else {
            &[12.0_f64, 12.0 * 3.0_f64.log2(), 12.0 * 5.0_f64.log2()][..]
        };
        let mut events = Vec::with_capacity(trajectory.len());
        for (index, point) in trajectory.into_iter().enumerate() {
            let panproto_gat::ModelValue::List(coordinates) = point else {
                return Err(ScheduleError::GisWalk {
                    walk: name.to_owned(),
                    detail: "free-abelian recipe returned a scalar carrier value".to_owned(),
                });
            };
            let semitones = coordinates
                .iter()
                .zip(basis)
                .map(|(coordinate, basis)| match coordinate {
                    panproto_gat::ModelValue::Int(value) => Ok(*value as f64 * basis),
                    _ => Err(ScheduleError::GisWalk {
                        walk: name.to_owned(),
                        detail: "free-abelian coordinates must be signed integers".to_owned(),
                    }),
                })
                .sum::<Result<f64, _>>()?;
            let pitch = 60_i64.saturating_add(semitones.round() as i64);
            let pitch = u8::try_from(pitch).map_err(|_| ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail: format!(
                    "coordinate projection realized pitch {pitch} outside MIDI 0..=127"
                ),
            })?;
            events.push(
                MidiEvent::new(
                    Ticks::try_from(index).unwrap_or(Ticks::MAX) * step_ticks,
                    step_ticks,
                    pitch,
                    100,
                    env.channel,
                )
                .expect("positive duration and valid MIDI fields were checked"),
            );
        }
        return Ok((Pattern::from_events(events, name), span));
    }
    let crate::ast::GisWalkValue::Scalar(start) = start else {
        return Err(ScheduleError::GisWalk {
            walk: name.to_owned(),
            detail: format!("recipe `{space}` requires a scalar start, not a coordinate list"),
        });
    };
    let scalar_steps = steps
        .iter()
        .map(|(step, weight)| match step {
            crate::ast::GisWalkValue::Scalar(step) => Ok((*step, *weight)),
            crate::ast::GisWalkValue::Coordinates(_) => Err(ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail: format!("recipe `{space}` requires scalar step keys, not coordinate lists"),
            }),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let start = *start;
    let steps = scalar_steps.as_slice();
    let span = Ticks::from(env.bars) * env.bar_ticks();
    let event_count = usize::try_from((span / step_ticks).max(1)).unwrap_or(usize::MAX);
    let path = env.seed_path.child(SeedLabel::Name(name.to_owned()));
    let ordered_pitch_space = matches!(
        space,
        "12tet"
            | "twelve_tet"
            | "19edo"
            | "nineteen_edo"
            | "22edo"
            | "twenty_two_edo"
            | "24edo"
            | "twenty_four_edo"
    );
    let trajectory = if let (Some(boundary), true) = (boundary, ordered_pitch_space) {
        // Resolve through the recipe registry first, then retain the absolute
        // MIDI register in the typed ordered carrier that supplies lawful
        // reflect/clamp projections to the existing generic GisWalk.
        neume_recipe::resolve_pitch_gis(space).map_err(|detail| ScheduleError::GisWalk {
            walk: name.to_owned(),
            detail,
        })?;
        if boundary.lower > boundary.upper {
            return Err(ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail: format!(
                    "bounds must be ordered, got {}..{}",
                    boundary.lower, boundary.upper
                ),
            });
        }
        let policy = match boundary.kind {
            crate::ast::GisWalkBoundaryKind::Reflect => neume_stoch::Boundary::reflect(
                OrderedPitch(boundary.lower),
                OrderedPitch(boundary.upper),
                reflect_ordered_pitch,
            ),
            crate::ast::GisWalkBoundaryKind::Clamp => neume_stoch::Boundary::clamp(
                OrderedPitch(boundary.lower),
                OrderedPitch(boundary.upper),
                clamp_ordered_pitch,
            ),
        };
        let walk = neume_stoch::GisWalk::weighted(
            OrderedPitch(start),
            steps
                .iter()
                .map(|(step, weight)| (*weight, SignedPitchStep(*step))),
            policy,
        )
        .map_err(|error| ScheduleError::GisWalk {
            walk: name.to_owned(),
            detail: error.to_string(),
        })?;
        walk.trajectory(event_count.saturating_sub(1), &path)
            .map_err(|error| ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail: error.to_string(),
            })?
            .into_iter()
            .map(|pitch| pitch.0)
            .collect::<Vec<_>>()
    } else {
        let dynamic_boundary = match boundary {
            None => neume_stoch::DynBoundary::Wrap,
            Some(crate::ast::GisWalkBoundary {
                lower,
                upper,
                kind: crate::ast::GisWalkBoundaryKind::Reflect,
            }) => neume_stoch::DynBoundary::Reflect {
                lo: panproto_gat::ModelValue::Int(lower),
                hi: panproto_gat::ModelValue::Int(upper),
            },
            Some(crate::ast::GisWalkBoundary {
                lower,
                upper,
                kind: crate::ast::GisWalkBoundaryKind::Clamp,
            }) => neume_stoch::DynBoundary::Clamp {
                lo: panproto_gat::ModelValue::Int(lower),
                hi: panproto_gat::ModelValue::Int(upper),
            },
        };
        let walk = neume_recipe::resolve_gis_walk(
            space,
            panproto_gat::ModelValue::Int(start),
            steps
                .iter()
                .map(|(step, weight)| (*weight, panproto_gat::ModelValue::Int(*step))),
            dynamic_boundary,
        )
        .map_err(|error| ScheduleError::GisWalk {
            walk: name.to_owned(),
            detail: error.to_string(),
        })?;
        walk.trajectory(event_count.saturating_sub(1), &path)
            .map_err(|error| ScheduleError::GisWalk {
                walk: name.to_owned(),
                detail: error.to_string(),
            })?
            .into_iter()
            .map(|value| match value {
                panproto_gat::ModelValue::Int(value) => Ok(value),
                _ => Err(ScheduleError::GisWalk {
                    walk: name.to_owned(),
                    detail: "pitch walks require an integer-valued recipe carrier".to_owned(),
                }),
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    let modulus = match space {
        "19edo" | "nineteen_edo" => 19,
        "22edo" | "twenty_two_edo" => 22,
        "24edo" | "twenty_four_edo" => 24,
        _ => 12_i64,
    };
    let mut previous = start;
    let mut events = Vec::with_capacity(trajectory.len());
    for (index, value) in trajectory.into_iter().enumerate() {
        let pitch = if boundary.is_some() || index == 0 {
            value
        } else {
            let pitch_class = value.rem_euclid(modulus);
            let octave = previous.div_euclid(modulus);
            [-1_i64, 0, 1]
                .into_iter()
                .map(|shift| (octave + shift) * modulus + pitch_class)
                .min_by_key(|candidate| (candidate - previous).abs())
                .expect("three octave candidates are non-empty")
        };
        let pitch = u8::try_from(pitch).map_err(|_| ScheduleError::GisWalk {
            walk: name.to_owned(),
            detail: format!("realized pitch {pitch} is outside MIDI 0..=127"),
        })?;
        previous = i64::from(pitch);
        events.push(
            MidiEvent::new(
                Ticks::try_from(index).unwrap_or(Ticks::MAX) * step_ticks,
                step_ticks,
                pitch,
                100,
                env.channel,
            )
            .expect("positive duration and valid MIDI fields were checked"),
        );
    }
    Ok((Pattern::from_events(events, name), span))
}

/// Evaluate a voice / let body to a `(Pattern<MidiEvent>, span)` pair. `span` is
/// the *declared* length in ticks, which matters for sequential
/// composition: a four-bar `rest(4)` pattern carries no events but
/// still occupies four bars when concatenated with `>>`.
fn eval_pattern_expr(
    expr: &Expr,
    env: &PatternEnv,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    if matches!(
        expr,
        Expr::Call { .. }
            | Expr::Invoke { .. }
            | Expr::Index { .. }
            | Expr::Perform { .. }
            | Expr::WithInstance { .. }
    ) && let Some(prepared) = prepared_score_term(expr, &env.selectors)
    {
        return eval_pattern_expr(&prepared, env);
    }
    match expr {
        Expr::Hole { name, .. } => {
            Err(env.selection_error(crate::eval::EvalError::UnfilledHole(name.clone())))
        }
        Expr::If {
            cond,
            then,
            otherwise,
        } => {
            let take_then = crate::eval::selector_bool(&env.selectors, cond, "if")
                .map_err(|source| env.selection_error(source))?;
            eval_pattern_expr(if take_then { then } else { otherwise }, env)
        }
        Expr::Match { scrutinee, cases } => {
            let (body, selectors) = crate::eval::eval_selector(&env.selectors, scrutinee)
                .and_then(|value| {
                    crate::eval::select_match(&env.selectors, scrutinee, &value, cases)
                })
                .map_err(|source| env.selection_error(source))?;
            eval_pattern_expr(
                body,
                &PatternEnv {
                    selectors,
                    ..env.clone()
                },
            )
        }
        Expr::Destructure {
            pat, value, body, ..
        } => {
            let selectors = crate::eval::eval_selector(&env.selectors, value)
                .and_then(|value| crate::eval::destructure(&env.selectors, pat, &value))
                .map_err(|source| env.selection_error(source))?;
            eval_pattern_expr(
                body,
                &PatternEnv {
                    selectors,
                    ..env.clone()
                },
            )
        }
        Expr::Let { name, value, body }
            if crate::eval::is_selector_binding(&env.selectors, value) =>
        {
            let scalar = crate::eval::eval_selector(&env.selectors, value)
                .map_err(|source| env.selection_error(source))?;
            let selectors = env.selectors.bind(name, scalar);
            eval_pattern_expr(
                body,
                &PatternEnv {
                    selectors,
                    ..env.clone()
                },
            )
        }
        Expr::MiniString { source } => {
            let opts = MiniOptions {
                duration_bars: 1,
                bar_ticks: env.bar_ticks(),
                velocity: 100,
                channel: env.channel,
                name: "",
            };
            let pattern =
                parse_mini_in_env(source, &opts, env).map_err(|e| ScheduleError::Mini {
                    voice: env.voice_name.clone(),
                    source: e,
                })?;
            Ok((pattern, env.bar_ticks()))
        }
        Expr::Solve {
            slots,
            hole,
            constraints,
            plan,
            seed,
            objective,
            live: _,
        } => eval_solve_expr(
            *slots,
            *hole,
            constraints,
            plan,
            *seed,
            objective.as_deref(),
            env,
        ),
        Expr::SolveChain { levels } => eval_solve_chain_expr(levels, env),
        Expr::GisWalk {
            name,
            space,
            start,
            steps,
            boundary,
            every,
        } => eval_gis_walk_expr(name, space, start, steps, *boundary, *every, env),
        Expr::Identifier { name, span } => {
            if let Some(bound) = env.bindings.get(name) {
                return Ok(bound.clone());
            }
            if let Some(compiled) = prepared_score_term(expr, &env.selectors) {
                return eval_pattern_expr(&compiled, env);
            }
            Err(ScheduleError::UnknownBinding {
                name: name.clone(),
                span: Some(*span),
            })
        }
        Expr::QualifiedIdent { .. } | Expr::FieldAccess { .. }
            if let Some(compiled) = prepared_score_term(expr, &env.selectors) =>
        {
            eval_pattern_expr(&compiled, env)
        }
        Expr::Compose { left, right } => {
            let (pa, sa) = eval_pattern_expr(left, env)?;
            let (pb, sb) = eval_pattern_expr(right, env)?;
            let shifted = pb.shift(sa);
            Ok((pa.merge(&shifted), sa + sb))
        }
        Expr::Stack { left, right } => {
            let (pa, sa) = eval_pattern_expr(left, env)?;
            let (pb, sb) = eval_pattern_expr(right, env)?;
            Ok((pa.merge(&pb), sa.max(sb)))
        }
        Expr::Pipe { left, right, .. } => {
            let (p, span) = eval_pattern_expr(left, env)?;
            apply_transform(&p, span, right, env)
        }
        Expr::WeightedChoice {
            span, label, items, ..
        } => eval_weighted_choice(items, label.as_deref(), Some(*span), env),
        Expr::LoopForever { body } => {
            // Bounded expansion: repeat the body a fixed number of
            // times so the schedule terminates. The user typically
            // wraps `loop forever { ... }` inside an arrangement
            // section whose `bars` range tells the launcher how long
            // to play; we use that hint when available, falling back
            // to 16 repetitions otherwise.
            let (p, sb) = eval_pattern_expr(body, env)?;
            let n: u32 = 16;
            let period = sb.max(env.bar_ticks());
            Ok((p.repeat(n, period), period * Ticks::from(n)))
        }
        Expr::Cycle { body } => {
            // A cycle expands to four repetitions for the finite
            // schedule materialiser.
            let (p, sb) = eval_pattern_expr(body, env)?;
            let period = sb.max(env.bar_ticks());
            Ok((p.repeat(4, period), period * 4))
        }
        Expr::Call {
            func,
            args,
            kwargs,
            span,
        } => apply_function(func, args, kwargs, Some(*span), env),
        Expr::Seed { label, body } => {
            let seed_path = env.seed_path.child(SeedLabel::Name(label.clone()));
            let inner = PatternEnv {
                bindings: env.bindings,
                selectors: env.selectors.clone(),
                scan_steps: env.scan_steps,
                registry: env.registry,
                transform_trace: env.transform_trace,
                pitch_bends: env.pitch_bends,
                pitch_gesture_evidence: env.pitch_gesture_evidence,
                distributions: env.distributions,
                markov_chains: env.markov_chains,
                sieves: env.sieves,
                transform_env: env.transform_env,
                long_transforms: env.long_transforms,
                solver_plans: env.solver_plans,
                key: env.key,
                scale: env.scale,
                root: env.root,
                tuning: env.tuning,
                bpm: env.bpm,
                bars: env.bars,
                ppq: env.ppq,
                cycle: env.cycle.clone(),
                channel: env.channel,
                voice_name: env.voice_name.clone(),
                seed_path,
                seed_sites: env.seed_sites,
                seed_occurrence: env.seed_occurrence,
            };
            eval_pattern_expr(body, &inner)
        }
        Expr::Do { body } => {
            // Sequential block: `let` steps add to the local
            // pattern-binding scope; `yield expr` and bare-expression
            // steps evaluate as patterns. The block's value is the
            // last yielded / evaluated pattern, or an empty pattern
            // of one bar when the block produces no yield.
            let mut local_bindings = env.bindings.clone();
            let mut last: Option<(Pattern<MidiEvent>, Ticks)> = None;
            for step in body {
                match step {
                    crate::ast::DoStmt::Let { name, value } => {
                        let inner_env = PatternEnv {
                            bindings: &local_bindings,
                            selectors: env.selectors.clone(),
                            scan_steps: env.scan_steps,
                            registry: env.registry,
                            transform_trace: env.transform_trace,
                            pitch_bends: env.pitch_bends,
                            pitch_gesture_evidence: env.pitch_gesture_evidence,
                            distributions: env.distributions,
                            markov_chains: env.markov_chains,
                            sieves: env.sieves,
                            transform_env: env.transform_env,
                            long_transforms: env.long_transforms,
                            solver_plans: env.solver_plans,
                            key: env.key,
                            scale: env.scale,
                            root: env.root,
                            tuning: env.tuning,
                            bpm: env.bpm,
                            bars: env.bars,
                            ppq: env.ppq,
                            cycle: env.cycle.clone(),
                            channel: env.channel,
                            voice_name: env.voice_name.clone(),
                            seed_path: env.seed_path.clone(),
                            seed_sites: env.seed_sites,
                            seed_occurrence: env.seed_occurrence,
                        };
                        let (pat, span) = eval_pattern_expr(value, &inner_env)?;
                        local_bindings.insert(name.clone(), (pat, span));
                    }
                    crate::ast::DoStmt::Yield { value } | crate::ast::DoStmt::Expr { value } => {
                        let inner_env = PatternEnv {
                            bindings: &local_bindings,
                            selectors: env.selectors.clone(),
                            scan_steps: env.scan_steps,
                            registry: env.registry,
                            transform_trace: env.transform_trace,
                            pitch_bends: env.pitch_bends,
                            pitch_gesture_evidence: env.pitch_gesture_evidence,
                            distributions: env.distributions,
                            markov_chains: env.markov_chains,
                            sieves: env.sieves,
                            transform_env: env.transform_env,
                            long_transforms: env.long_transforms,
                            solver_plans: env.solver_plans,
                            key: env.key,
                            scale: env.scale,
                            root: env.root,
                            tuning: env.tuning,
                            bpm: env.bpm,
                            bars: env.bars,
                            ppq: env.ppq,
                            cycle: env.cycle.clone(),
                            channel: env.channel,
                            voice_name: env.voice_name.clone(),
                            seed_path: env.seed_path.clone(),
                            seed_sites: env.seed_sites,
                            seed_occurrence: env.seed_occurrence,
                        };
                        last = Some(eval_pattern_expr(value, &inner_env)?);
                    }
                }
            }
            Ok(last
                .unwrap_or_else(|| (Pattern::empty(""), Ticks::from(env.bars) * env.bar_ticks())))
        }
        Expr::Branch { tag: _, body } => {
            // Pure-evaluation policy: take the branch's body. The
            // runtime's improv kernel is the place to implement
            // nondeterministic choice; in pattern context every
            // branch evaluates to its body so the static schedule
            // is well-defined.
            eval_pattern_expr(body, env)
        }
        Expr::Commit { .. } => {
            // A `commit :tag` outside a `branch ... commit ...`
            // structure denotes the empty pattern at audio rate. The
            // kernel-level evaluator surfaces unmatched commits as
            // hard errors; here we treat it as a benign no-op since
            // pattern context has no notion of branch selection.
            Ok((Pattern::empty(""), Ticks::from(env.bars) * env.bar_ticks()))
        }
        Expr::Perform { .. } => {
            // `perform :op(args)` outside an improv kernel evaluates
            // to silence: the schedule layer has no effect handlers
            // to dispatch to. The kernel module's interpreter
            // dispatches inside `improv kernel ... handler do ...`.
            Ok((Pattern::empty(""), Ticks::from(env.bars) * env.bar_ticks()))
        }
        other => Err(ScheduleError::UnschedulableVoiceBody {
            voice: env.voice_name.clone(),
            form: expr_form_tag(other),
        }),
    }
}

fn parse_mini_in_env(
    source: &str,
    options: &MiniOptions<'_>,
    env: &PatternEnv<'_>,
) -> Result<Pattern<MidiEvent>, MiniError> {
    let frame = neume_genres::modal_frame(env.scale)
        .or_else(|| neume_genres::modal_frame_for_recipe(env.scale));
    frame.map_or_else(
        || parse_mini(source, options),
        |frame| {
            let root =
                resolve_pitch_origin(env.root, env.key).ok_or(MiniError::MissingDegreeRoot)?;
            parse_mini_with_degrees(
                source,
                options,
                MiniDegrees {
                    coordinates: &frame.ascent,
                    degree_count: frame.degree_count(),
                    root,
                },
            )
        },
    )
}

fn resolve_pitch_origin(root: &str, key: &str) -> Option<u8> {
    [root, key].into_iter().find_map(|token| {
        crate::mini::resolve_token(token).or_else(|| {
            (!token.is_empty())
                .then(|| crate::mini::resolve_token(&format!("{token}4")))
                .flatten()
        })
    })
}

fn scan_pattern(
    initial: &Pattern<MidiEvent>,
    initial_span: Ticks,
    args: &[Expr],
    kwargs: &[crate::ast::KwArg],
    occurrence: u64,
    source_span: Option<Span>,
    env: &PatternEnv,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    const MAX_TERMS: u64 = 64;
    const MAX_EVENTS: usize = 262_144;
    const MAX_STEPS: u64 = 4_096;
    let error = |detail: String| ScheduleError::PatternTransformError {
        transform: "scan".to_owned(),
        detail,
        span: source_span,
    };
    let arguments = match (args, kwargs) {
        ([count, step], []) => Some((count, step)),
        ([], [_, _]) => named_argument(kwargs, "count").zip(named_argument(kwargs, "step")),
        _ => None,
    };
    let (count, step) = arguments
        .filter(|(_, step)| stage_call(step).is_some())
        .ok_or_else(|| {
            error("write scan(count, transform) or scan(count=..., step=...)".to_owned())
        })?;
    let count = crate::eval::eval_selector(&env.selectors, count)
        .map_err(|err| error(err.to_string()))?
        .as_number()
        .filter(|value| value.fract() == 0.0 && (1.0..=MAX_TERMS as f64).contains(value))
        .ok_or_else(|| error(format!("count must be an integer from 1 to {MAX_TERMS}")))?
        as u64;

    let bends = RefCell::default();
    let evidence = RefCell::default();
    let budget = Cell::new(MAX_STEPS);
    let budget = env.scan_steps.unwrap_or(&budget);
    let path = env
        .seed_path
        .child(SeedLabel::Name("scan".to_owned()))
        .child(SeedLabel::Index(occurrence));
    let mut events = Vec::new();
    let mut total: Ticks = 0;
    let (mut term, mut span) = (initial.clone(), initial_span);
    for index in 0..count {
        if index != 0 {
            budget.set(budget.get().checked_sub(1).ok_or_else(|| {
                error(format!(
                    "nested scans exceed {MAX_STEPS} transform applications"
                ))
            })?);
            let step_env = PatternEnv {
                scan_steps: Some(budget),
                pitch_bends: &bends,
                pitch_gesture_evidence: &evidence,
                seed_path: path.child(SeedLabel::Index(index)),
                ..env.clone()
            };
            (term, span) = apply_transform(&term, span, step, &step_env)?;
            if !bends.borrow().is_empty() || !evidence.borrow().is_empty() {
                return Err(error(
                    "the step must return notes only. Put pitch gestures after scan".to_owned(),
                ));
            }
        }
        if events.len().saturating_add(term.len()) > MAX_EVENTS {
            return Err(error(format!("result exceeds {MAX_EVENTS} events")));
        }
        let end = total
            .checked_add(span)
            .filter(|_| total.checked_add(term.duration_ticks()).is_some())
            .ok_or_else(|| error("result exceeds the tick range".to_owned()))?;
        events.extend(term.events().iter().map(|event| event.shift(total)));
        total = end;
    }
    Ok((Pattern::from_events(events, initial.name.clone()), total))
}

fn prepared_score_term(expr: &Expr, selectors: &crate::eval::Env) -> Option<std::sync::Arc<Expr>> {
    let name = if matches!(
        expr,
        Expr::Call { .. }
            | Expr::Invoke { .. }
            | Expr::Index { .. }
            | Expr::Perform { .. }
            | Expr::WithInstance { .. }
    ) {
        selectors.lookup("$score")?;
        crate::elaborate::score_use_name(expr)
    } else {
        crate::eval::selector_path(expr)?
    };
    match selectors.lookup(&name) {
        Some(crate::eval::Value::PreparedScore(term)) => Some(term),
        _ => None,
    }
}

fn apply_transform(
    p: &Pattern<MidiEvent>,
    span: Ticks,
    rhs: &Expr,
    env: &PatternEnv,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    let error_span = rhs.span();
    let prepared = prepared_score_term(rhs, &env.selectors);
    let rhs = prepared.as_deref().unwrap_or(rhs);
    let (func, args, kwargs) = match rhs {
        Expr::Call {
            func, args, kwargs, ..
        } => (func.as_str(), args.as_slice(), kwargs.as_slice()),
        Expr::Identifier { name, .. } => (name.as_str(), &[][..], &[][..]),
        other => {
            return Err(ScheduleError::UnschedulableVoiceBody {
                voice: env.voice_name.clone(),
                form: expr_form_tag(other),
            });
        }
    };

    let occurrence = error_span.filter(|span| !span.is_empty()).map_or_else(
        || {
            let occurrence = env.seed_occurrence.get();
            env.seed_occurrence.set(occurrence.saturating_add(1));
            occurrence
        },
        |span| {
            env.seed_sites
                .iter()
                .position(|start| *start == span.start)
                .map_or(u64::from(span.start), |index| index as u64)
        },
    );
    let seed_override = kwargs
        .iter()
        .find(|kw| kw.key == "seed")
        .and_then(|kw| eval_numeric_const(&kw.value))
        .filter(|value| value.is_finite() && *value >= 0.0 && value.fract() == 0.0)
        .map(|value| value as u64);

    if func == "scan"
        && env.registry.get(func).is_none()
        && !env.transform_env.contains_key(func)
        && !env.long_transforms.contains_key(func)
    {
        return scan_pattern(p, span, args, kwargs, occurrence, error_span, env);
    }

    // `compose(l1, l2, ..., lN)` is the transform-of-transforms combinator
    // documented in the categorical-content header of the example
    // programs. Apply each transform in left-to-right order, threading the
    // pattern through. Empty `compose()` is the identity transform.
    if func == "compose" {
        let mut out = p.clone();
        let mut cur_span = span;
        let compose_path = seed_override.map_or_else(
            || {
                env.seed_path
                    .child(SeedLabel::Name("compose".to_owned()))
                    .child(SeedLabel::Index(occurrence))
            },
            SeedPath::root,
        );
        let compose_env = PatternEnv {
            bindings: env.bindings,
            selectors: env.selectors.clone(),
            scan_steps: env.scan_steps,
            registry: env.registry,
            transform_trace: env.transform_trace,
            pitch_bends: env.pitch_bends,
            pitch_gesture_evidence: env.pitch_gesture_evidence,
            distributions: env.distributions,
            markov_chains: env.markov_chains,
            sieves: env.sieves,
            transform_env: env.transform_env,
            long_transforms: env.long_transforms,
            solver_plans: env.solver_plans,
            key: env.key,
            scale: env.scale,
            root: env.root,
            tuning: env.tuning,
            bpm: env.bpm,
            bars: env.bars,
            ppq: env.ppq,
            cycle: env.cycle.clone(),
            channel: env.channel,
            voice_name: env.voice_name.clone(),
            seed_path: compose_path,
            seed_sites: env.seed_sites,
            seed_occurrence: env.seed_occurrence,
        };
        for arg in args {
            let (next, next_span) = apply_transform(&out, cur_span, arg, &compose_env)?;
            out = next;
            cur_span = next_span;
        }
        return Ok((out, cur_span));
    }

    // Dispatch through the panproto-vcs-friendly transform registry.
    // Built-in transform names live in `neume_pattern_transform::default_registry()`; the
    // user-defined `transform_env` / `long_transforms` paths remain as fallback for
    // short-form `let f = humanize(...)` transforms (which expand to expression
    // bodies that re-enter the evaluator) and long-form `transform NAME : src -> tgt`
    // rule tables (which apply pitch rewrites against a recipe domain).
    let registry = env.registry;
    let mut transform_args: Vec<PatternTransformArg> =
        args.iter().map(expr_to_transform_arg).collect();
    let mut transform_cycle = env.cycle.clone();
    if func == "punctuate" {
        let name =
            transform_args_field(args).ok_or_else(|| ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: "expected a punctuation name symbol".to_owned(),
                span: error_span,
            })?;
        let punctuation = neume_genres::punctuation(name).ok_or_else(|| {
            ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: format!("unknown punctuation `{name}`"),
                span: error_span,
            }
        })?;
        let strength = named_argument(kwargs, "strength")
            .or_else(|| args.get(1))
            .and_then(eval_numeric_const)
            .unwrap_or(1.0);
        let stroke_names = punctuation
            .strokes
            .iter()
            .map(|stroke| stroke.stroke)
            .collect::<std::collections::BTreeSet<_>>();
        let mut bindings = Vec::with_capacity(stroke_names.len());
        for stroke in stroke_names {
            let pitch = punctuation_stroke_pitch(stroke).ok_or_else(|| {
                ScheduleError::PatternTransformError {
                    transform: func.to_owned(),
                    detail: format!("punctuation stroke `{stroke}` has no MIDI binding"),
                    span: error_span,
                }
            })?;
            bindings.push(StrokeBinding {
                stroke: stroke.to_owned(),
                pitch,
                channel: env.channel,
            });
        }
        transform_args = neume_genres::punctuation_transform_args(punctuation, &bindings, strength);
        transform_cycle = neume_genres::punctuation_cycle(punctuation, 1).ok_or_else(|| {
            ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: format!("punctuation `{name}` has no valid cycle"),
                span: error_span,
            }
        })?;
        let fitted_pulse = (span / Ticks::from(transform_cycle.pulse_count())).max(1);
        transform_cycle = CycleForm::new(
            fitted_pulse,
            transform_cycle.groups().to_vec(),
            transform_cycle.anchor(),
            transform_cycle.group_labels().to_vec(),
        )
        .map_err(|error| ScheduleError::PatternTransformError {
            transform: func.to_owned(),
            detail: error.to_string(),
            span: error_span,
        })?;
    } else if func == "role" {
        let names = args
            .iter()
            .filter_map(|argument| match argument {
                Expr::Symbol { name } | Expr::Identifier { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let (scheme_name, role_name) = match names.as_slice() {
            [role_name] => {
                let mut matches = neume_genres::ROLE_SCHEMES
                    .iter()
                    .filter(|(_, scheme)| scheme.roles.iter().any(|role| role.name == **role_name))
                    .map(|(name, _)| *name)
                    .collect::<Vec<_>>();
                matches.sort_unstable();
                if matches.len() != 1 {
                    return Err(ScheduleError::PatternTransformError {
                        transform: func.to_owned(),
                        detail: format!(
                            "role `{role_name}` resolves to {} schemes; use role(:scheme, :role)",
                            matches.len()
                        ),
                        span: error_span,
                    });
                }
                (matches[0], *role_name)
            }
            [scheme_name, role_name] => (*scheme_name, *role_name),
            _ => {
                return Err(ScheduleError::PatternTransformError {
                    transform: func.to_owned(),
                    detail: "expected role(:role) or role(:scheme, :role)".to_owned(),
                    span: error_span,
                });
            }
        };
        let scheme = neume_genres::role_scheme(scheme_name).ok_or_else(|| {
            ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: format!("unknown role scheme `{scheme_name}`"),
                span: error_span,
            }
        })?;
        transform_args = neume_genres::role_transform_args(scheme, role_name).ok_or_else(|| {
            ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: format!("scheme `{scheme_name}` has no role `{role_name}`"),
                span: error_span,
            }
        })?;
        transform_cycle = CycleForm::new(
            (span / Ticks::from(scheme.cycle.pulse_count())).max(1),
            scheme.cycle.groups().to_vec(),
            scheme.cycle.anchor(),
            scheme.cycle.group_labels().to_vec(),
        )
        .map_err(|error| ScheduleError::PatternTransformError {
            transform: func.to_owned(),
            detail: error.to_string(),
            span: error_span,
        })?;
    } else if matches!(func, "quantize" | "mode_walk") {
        let name =
            transform_args_field(args).ok_or_else(|| ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: "expected a modal-frame name symbol".to_owned(),
                span: error_span,
            })?;
        let frame = neume_genres::modal_frame(name)
            .or_else(|| neume_genres::modal_frame_for_recipe(name))
            .ok_or_else(|| ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: format!("unknown modal frame or recipe `{name}`"),
                span: error_span,
            })?;
        transform_args = vec![PatternTransformArg::Symbol(frame.name.clone())];
        transform_args.extend(frame.transform_arguments());
        if func == "mode_walk" {
            transform_args.extend(args.iter().skip(1).map(expr_to_transform_arg));
            if args.len() < 2
                && let Some(step) = named_argument(kwargs, "step")
            {
                transform_args.push(expr_to_transform_arg(step));
            }
        }
    } else if func == "laya" {
        let numerator = args.first().or_else(|| named_argument(kwargs, "numerator"));
        let denominator = args
            .get(1)
            .or_else(|| named_argument(kwargs, "denominator"));
        transform_args = [numerator, denominator]
            .into_iter()
            .flatten()
            .map(expr_to_transform_arg)
            .collect();
    } else if func == "series" && transform_args.len() < 3 {
        if transform_args.len() == 1 {
            transform_args.push(PatternTransformArg::Int(0));
        }
        transform_args.push(PatternTransformArg::UInt(tuning_edo(env.tuning)));
    }
    let ctx = PatternTransformContext {
        span,
        cycle: transform_cycle,
        ppq: env.ppq,
        channel: env.channel,
        voice_name: env.voice_name.clone(),
        seed_path: env.seed_path.clone(),
        seed_occurrence: occurrence,
        seed_override,
    };
    if func == "process" {
        let process = build_process(args, error_span, &ctx)?;
        record_transform_application(env, func, args, kwargs, seed_override);
        return neume_pattern_transform::unfold(p, &process, registry, &ctx).map_err(|error| {
            ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: error.to_string(),
                span: error_span,
            }
        });
    }
    if func == "groove" {
        let name =
            transform_args_field(args).ok_or_else(|| ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: "expected a groove recipe name symbol".to_owned(),
                span: error_span,
            })?;
        let recipe = neume_genres::groove_recipe(name).ok_or_else(|| {
            ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: format!("unknown groove recipe `{name}`"),
                span: error_span,
            }
        })?;
        let strength = args.get(1).and_then(eval_numeric_const).unwrap_or(1.0);
        if !strength.is_finite() || strength < 0.0 {
            return Err(ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: "strength must be finite and non-negative".to_owned(),
                span: error_span,
            });
        }
        record_transform_application(env, func, args, kwargs, seed_override);
        let mut output = p.clone();
        let mut output_span = span;
        for (transform_name, mut compiled_args) in
            neume_genres::groove_transform_chain(recipe, env.bpm, env.ppq, Ticks::from(env.ppq) / 4)
        {
            scale_groove_args(&transform_name, &mut compiled_args, strength);
            let (next, next_span) = registry
                .apply(&transform_name, &output, &compiled_args, &ctx)
                .map_err(|error| ScheduleError::PatternTransformError {
                    transform: transform_name.clone(),
                    detail: error.to_string(),
                    span: error_span,
                })?;
            output = next;
            output_span = next_span;
        }
        return Ok((output, output_span));
    }
    if func == "ornament" {
        let family =
            transform_args_field(args).ok_or_else(|| ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: "expected an ornament family symbol".to_owned(),
                span: error_span,
            })?;
        let mut positional = args.iter().skip(1);
        let explicit_tuning = positional
            .clone()
            .next()
            .and_then(|argument| match argument {
                Expr::Symbol { name } | Expr::StringLit { value: name } => {
                    neume_synth::TuningTable::named(name)
                }
                _ => None,
            });
        if explicit_tuning.is_some() {
            positional.next();
        }
        let tuning = explicit_tuning
            .or_else(|| env.tuning.and_then(neume_synth::TuningTable::named))
            .unwrap_or_else(|| neume_synth::TuningTable::edo(12).with_name("12tet"));
        let mut params = positional
            .enumerate()
            .map(|(index, argument)| {
                let value = eval_numeric_const(argument)
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| ScheduleError::PatternTransformError {
                        transform: func.to_owned(),
                        detail: format!(
                            "ornament positional parameter {} must be finite and numeric",
                            index + 1
                        ),
                        span: error_span,
                    })?;
                let name = ORNAMENT_POSITIONAL_NAMES.get(index).ok_or_else(|| {
                    ScheduleError::PatternTransformError {
                        transform: func.to_owned(),
                        detail: "too many positional ornament parameters".to_owned(),
                        span: error_span,
                    }
                })?;
                Ok(((*name).to_owned(), value))
            })
            .collect::<Result<Vec<_>, _>>()?;
        params.extend(
            kwargs
                .iter()
                .map(|kwarg| {
                    eval_numeric_const(&kwarg.value)
                        .filter(|value| value.is_finite())
                        .map(|value| (kwarg.key.clone(), value))
                        .ok_or_else(|| ScheduleError::PatternTransformError {
                            transform: func.to_owned(),
                            detail: format!(
                                "ornament parameter `{}` must be finite and numeric",
                                kwarg.key
                            ),
                            span: error_span,
                        })
                })
                .collect::<Result<Vec<_>, _>>()?,
        );
        let realized = neume_pattern_transform::realize_ornament_pattern(
            p,
            family,
            &params,
            &tuning,
            env.ppq,
            &neume_pattern_transform::OrnamentRegistry::with_builtins(),
        )
        .map_err(|error| ScheduleError::PatternTransformError {
            transform: func.to_owned(),
            detail: error.to_string(),
            span: error_span,
        })?;
        let approximation =
            PitchGestureApproximation::new(ORNAMENT_GESTURE_SAMPLES, PitchRangeOverflow::Reject)
                .expect("the scheduler's ornament approximation is valid");
        let pitch = realized
            .realize_pitch(approximation, |gesture| {
                PitchGestureTarget::built_in_synth(
                    gesture.source_channel(),
                    PitchBendRange::new(2.0).expect("the built-in synth's bend range is valid"),
                )
            })
            .map_err(|error| ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: error.to_string(),
                span: error_span,
            })?;
        record_transform_application(env, func, args, kwargs, seed_override);
        env.pitch_bends
            .borrow_mut()
            .entry(env.voice_name.clone())
            .and_modify(|existing| *existing = existing.merge(&pitch.bends))
            .or_insert(pitch.bends);
        env.pitch_gesture_evidence
            .borrow_mut()
            .entry(env.voice_name.clone())
            .or_default()
            .extend(pitch.evidence);
        return Ok((realized.notes, span));
    }
    if let Some(_transform) = registry.get(func) {
        record_transform_application(env, func, args, kwargs, seed_override);
        return registry.apply(func, p, &transform_args, &ctx).map_err(|e| {
            ScheduleError::PatternTransformError {
                transform: func.to_owned(),
                detail: e.to_string(),
                span: error_span,
            }
        });
    }
    // Fallback: user-defined transforms (short form or long form).
    if let Some(body) = env.transform_env.get(func).cloned() {
        record_transform_application(env, func, args, kwargs, seed_override);
        let invocation_path = seed_override.map_or_else(
            || {
                env.seed_path
                    .child(SeedLabel::Name(func.to_owned()))
                    .child(SeedLabel::Index(occurrence))
            },
            SeedPath::root,
        );
        return eval_pattern_expr_with_extra_bindings(
            &body,
            env,
            "__in__",
            p,
            span,
            invocation_path,
        );
    }
    if let Some(rules) = env.long_transforms.get(func) {
        record_transform_application(env, func, args, kwargs, seed_override);
        return Ok((apply_long_transform_rules(p, rules), span));
    }
    // No built-in registry hit and no user-defined fallback: unknown transform.
    Err(ScheduleError::UnknownTransform {
        name: func.to_owned(),
        span: error_span,
    })
}

fn tuning_edo(tuning: Option<&str>) -> u32 {
    let Some(tuning) = tuning else {
        return 12;
    };
    if let Some(edo) = tuning
        .strip_suffix("edo")
        .and_then(|prefix| prefix.parse::<u32>().ok())
    {
        return edo;
    }
    match tuning {
        "sruti_22" => 22,
        "maqam_24edo" => 24,
        "makam_53edo" => 53,
        _ => 12,
    }
}

fn build_process(
    args: &[Expr],
    span: Option<Span>,
    ctx: &PatternTransformContext,
) -> Result<neume_pattern_transform::Process, ScheduleError> {
    let bad = |detail: String| ScheduleError::PatternTransformError {
        transform: "process".to_owned(),
        detail,
        span,
    };
    let kind =
        symbol_argument(args, 0).ok_or_else(|| bad("expected a process kind symbol".to_owned()))?;
    let integer = |index: usize, label: &str| {
        args.get(index)
            .and_then(eval_numeric_const)
            .filter(|value| value.fract() == 0.0 && *value >= 0.0)
            .and_then(|value| u32::try_from(value as u64).ok())
            .ok_or_else(|| bad(format!("{label} must be a non-negative integer")))
    };
    let positive = |index: usize, label: &str| {
        integer(index, label).and_then(|value| {
            (value > 0)
                .then_some(value)
                .ok_or_else(|| bad(format!("{label} must be a positive integer")))
        })
    };
    let cycles_index = match kind {
        "additive" | "transform" => 2,
        "automaton" | "rewrite" => 4,
        "phase" => 1,
        other => return Err(bad(format!("unknown process kind `:{other}`"))),
    };
    let cycles = positive(cycles_index, "process cycle count")?;
    let step = match kind {
        "additive" => neume_pattern_transform::StepFn::Additive {
            grow: positive(1, "additive growth")?,
        },
        "automaton" => {
            let rule = integer(1, "automaton rule")?
                .try_into()
                .map_err(|_| bad("automaton rule must be in 0..=255".to_owned()))?;
            let width = positive(2, "automaton width")?.min(u32::from(u8::MAX)) as u8;
            let note_map = match args.get(3).map(expr_to_transform_arg) {
                Some(PatternTransformArg::List(notes)) => notes
                    .iter()
                    .filter_map(|note| match note {
                        PatternTransformArg::Int(value) => u8::try_from(*value).ok(),
                        PatternTransformArg::UInt(value) => u8::try_from(*value).ok(),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                _ => return Err(bad("automaton note map must be an integer list".to_owned())),
            };
            neume_pattern_transform::StepFn::Automaton {
                rule,
                width,
                note_map,
            }
        }
        "rewrite" => {
            let rules = parse_rewrite_rules(
                args.get(1)
                    .ok_or_else(|| bad("rewrite process needs a rule list".to_owned()))?,
            )
            .map_err(&bad)?;
            let axiom = parse_process_symbols(
                args.get(2)
                    .ok_or_else(|| bad("rewrite process needs an axiom list".to_owned()))?,
            )
            .map_err(&bad)?;
            let max_word_len = rewrite_max_word_len(&rules, &axiom, cycles).map_err(&bad)?;
            let symbol_span = ctx.span / Ticks::try_from(max_word_len).unwrap_or(Ticks::MAX);
            if symbol_span <= 0 {
                return Err(bad(
                    "rewrite expansion is too large for the process cycle span".to_owned(),
                ));
            }
            let patterns = parse_rewrite_symbol_patterns(
                args.get(3)
                    .ok_or_else(|| bad("rewrite process needs symbol pitch lists".to_owned()))?,
                symbol_span,
                ctx.channel,
            )
            .map_err(&bad)?;
            neume_pattern_transform::StepFn::Rewrite {
                rules,
                realize: neume_pattern_transform::SymbolMap { axiom, patterns },
            }
        }
        "phase" => {
            let increment = args
                .get(2)
                .and_then(eval_numeric_const)
                .filter(|value| value.fract() == 0.0)
                .and_then(|value| i32::try_from(value as i64).ok())
                .ok_or_else(|| bad("phase process needs an integer tick increment".to_owned()))?;
            neume_pattern_transform::StepFn::PatternTransform {
                name: "delay".to_owned(),
                args: neume_pattern_transform::CycleArgs::Explicit(
                    (0..cycles)
                        .map(|cycle| {
                            i32::try_from(i64::from(cycle) * i64::from(increment))
                                .map(|offset| {
                                    vec![
                                        PatternTransformArg::Int(offset),
                                        PatternTransformArg::Symbol("ticks".to_owned()),
                                    ]
                                })
                                .map_err(|_| {
                                    bad("phase tick offset exceeds the supported range".to_owned())
                                })
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                ),
            }
        }
        "transform" => {
            let name = symbol_argument(args, 1).ok_or_else(|| {
                bad("transform process needs a registry transform name".to_owned())
            })?;
            let mode = symbol_argument(args, 3).unwrap_or("constant");
            let cycle_args = match mode {
                "constant" => neume_pattern_transform::CycleArgs::Constant(
                    args.iter().skip(4).map(expr_to_transform_arg).collect(),
                ),
                "ramp" => {
                    let start = args
                        .get(4)
                        .map(expr_to_transform_arg)
                        .ok_or_else(|| bad("ramp process needs a starting argument".to_owned()))?;
                    let increment = args.get(5).map(expr_to_transform_arg).ok_or_else(|| {
                        bad("ramp process needs an increment argument".to_owned())
                    })?;
                    neume_pattern_transform::CycleArgs::ArithmeticRamp {
                        start: vec![start],
                        step: vec![increment],
                    }
                }
                "explicit" => {
                    let cycles = match args.get(4).map(expr_to_transform_arg) {
                        Some(PatternTransformArg::List(cycles)) => cycles
                            .into_iter()
                            .map(|cycle| match cycle {
                                PatternTransformArg::List(values)
                                | PatternTransformArg::Tuple(values) => values,
                                scalar => vec![scalar],
                            })
                            .collect(),
                        _ => {
                            return Err(bad(
                                "explicit process arguments must be a nested list".to_owned()
                            ));
                        }
                    };
                    neume_pattern_transform::CycleArgs::Explicit(cycles)
                }
                other => return Err(bad(format!("unknown process argument mode `:{other}`"))),
            };
            neume_pattern_transform::StepFn::PatternTransform {
                name: name.to_owned(),
                args: cycle_args,
            }
        }
        _ => unreachable!("process kind was validated above"),
    };
    Ok(neume_pattern_transform::Process { step, cycles })
}

fn process_symbol(expression: &Expr) -> Option<&str> {
    match expression {
        Expr::Symbol { name } | Expr::Identifier { name, .. } | Expr::StringLit { value: name } => {
            Some(name)
        }
        _ => None,
    }
}

fn parse_process_symbols(expression: &Expr) -> Result<Vec<String>, String> {
    let Expr::ListExpr { items } = expression else {
        return Err("rewrite words must be symbol lists".to_owned());
    };
    items
        .iter()
        .map(|item| {
            process_symbol(item)
                .map(str::to_owned)
                .ok_or_else(|| "rewrite words may contain only symbols".to_owned())
        })
        .collect()
}

fn parse_rewrite_rules(expression: &Expr) -> Result<Vec<(String, Vec<String>)>, String> {
    let Expr::ListExpr { items } = expression else {
        return Err("rewrite rules must be a list of (symbol, word) tuples".to_owned());
    };
    items
        .iter()
        .map(|item| {
            let Expr::TupleExpr { items: pair } = item else {
                return Err("each rewrite rule must be a (symbol, word) tuple".to_owned());
            };
            let [left, right] = pair.as_slice() else {
                return Err("each rewrite rule must contain exactly two values".to_owned());
            };
            let left = process_symbol(left)
                .map(str::to_owned)
                .ok_or_else(|| "rewrite rule left side must be a symbol".to_owned())?;
            Ok((left, parse_process_symbols(right)?))
        })
        .collect()
}

fn parse_rewrite_symbol_patterns(
    expression: &Expr,
    symbol_span: Ticks,
    channel: u8,
) -> Result<BTreeMap<String, Pattern<MidiEvent>>, String> {
    let Expr::ListExpr { items } = expression else {
        return Err(
            "rewrite symbol patterns must be a list of (symbol, pitches) tuples".to_owned(),
        );
    };
    let mut patterns = BTreeMap::new();
    for item in items {
        let Expr::TupleExpr { items: pair } = item else {
            return Err("each symbol pattern must be a (symbol, pitches) tuple".to_owned());
        };
        let [symbol, pitches] = pair.as_slice() else {
            return Err("each symbol pattern must contain exactly two values".to_owned());
        };
        let symbol = process_symbol(symbol)
            .ok_or_else(|| "symbol-pattern key must be a symbol".to_owned())?
            .to_owned();
        let Expr::ListExpr { items: pitches } = pitches else {
            return Err("symbol-pattern pitches must be a list".to_owned());
        };
        if pitches.is_empty() {
            return Err(format!("symbol `{symbol}` needs at least one pitch"));
        }
        let count = Ticks::try_from(pitches.len())
            .map_err(|_| "symbol-pattern pitch count exceeds the tick carrier".to_owned())?;
        let events = pitches
            .iter()
            .enumerate()
            .map(|(index, pitch)| {
                let pitch = eval_numeric_const(pitch)
                    .filter(|value| value.fract() == 0.0 && (0.0..=127.0).contains(value))
                    .ok_or_else(|| format!("symbol `{symbol}` pitches must be MIDI integers"))?
                    as u8;
                let index = Ticks::try_from(index)
                    .map_err(|_| "symbol-pattern index exceeds the tick carrier".to_owned())?;
                let start = symbol_span.saturating_mul(index) / count;
                let end = symbol_span.saturating_mul(index + 1) / count;
                MidiEvent::new(start, end.saturating_sub(start).max(1), pitch, 100, channel)
                    .map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        if patterns
            .insert(
                symbol.clone(),
                Pattern::from_events(events, format!("rewrite:{symbol}")),
            )
            .is_some()
        {
            return Err(format!("duplicate symbol-pattern key `{symbol}`"));
        }
    }
    Ok(patterns)
}

fn rewrite_max_word_len(
    rules: &[(String, Vec<String>)],
    axiom: &[String],
    cycles: u32,
) -> Result<usize, String> {
    let table = rules
        .iter()
        .map(|(left, right)| (left.as_str(), right.as_slice()))
        .collect::<BTreeMap<_, _>>();
    let mut word = axiom.to_vec();
    let mut maximum = word.len();
    for _ in 1..cycles {
        let mut next = Vec::new();
        for symbol in &word {
            let replacement = table
                .get(symbol.as_str())
                .copied()
                .unwrap_or(std::slice::from_ref(symbol));
            if next.len().saturating_add(replacement.len()) > 4_096 {
                return Err("rewrite expansion exceeds 4096 symbols".to_owned());
            }
            next.extend(replacement.iter().cloned());
        }
        maximum = maximum.max(next.len());
        word = next;
    }
    if maximum == 0 {
        return Err("rewrite axiom and every emitted cycle must be non-empty".to_owned());
    }
    Ok(maximum)
}

/// Preserve the cycle boundaries of a process observation as a hierarchy.
#[must_use]
pub fn process_trace_hierarchy(
    trace: &neume_pattern_transform::ProcessTrace,
) -> neume_hierarchy::FreeHierarchy<MidiEvent> {
    neume_hierarchy::FreeHierarchy::node(
        "process",
        trace
            .observations
            .iter()
            .map(|observation| {
                neume_hierarchy::FreeHierarchy::node(
                    format!(
                        "cycle_{}@{}+{}",
                        observation.cycle, observation.offset, observation.span
                    ),
                    observation
                        .pattern
                        .events()
                        .iter()
                        .copied()
                        .map(neume_hierarchy::FreeHierarchy::leaf)
                        .collect(),
                )
            })
            .collect(),
    )
}

fn scale_groove_args(transform: &str, args: &mut [PatternTransformArg], strength: f64) {
    let scale_signed = |value: i32| (f64::from(value) * strength).round() as i32;
    let scale_unsigned = |value: u32| (f64::from(value) * strength).round().max(0.0) as u32;
    match (transform, args) {
        ("swing", [PatternTransformArg::Int(offset), ..]) => *offset = scale_signed(*offset),
        ("push_pull", [PatternTransformArg::List(offsets), ..]) => {
            for offset in offsets {
                if let PatternTransformArg::Tuple(fields) = offset
                    && let Some(PatternTransformArg::Int(value)) = fields.get_mut(1)
                {
                    *value = scale_signed(*value);
                }
            }
        }
        ("humanize" | "vinyl_drift", [PatternTransformArg::UInt(amount), ..]) => {
            *amount = scale_unsigned(*amount);
        }
        _ => {}
    }
}

fn record_transform_application(
    env: &PatternEnv<'_>,
    transform: &str,
    args: &[Expr],
    kwargs: &[crate::ast::KwArg],
    seed: Option<u64>,
) {
    let mut canonical_args = args.iter().map(render_expr).collect::<Vec<_>>();
    canonical_args.extend(
        kwargs
            .iter()
            .map(|kwarg| format!("{}={}", kwarg.key, render_expr(&kwarg.value))),
    );
    env.transform_trace
        .borrow_mut()
        .push(TransformApplicationTrace {
            voice: env.voice_name.clone(),
            transform: transform.to_owned(),
            args: canonical_args,
            seed,
        });
}

/// Evaluate a `weighted_choice [(p1, x1), (p2, x2), ...]` expression.
/// The items are expected to be tuple expressions `(weight, value)`;
/// the evaluator draws one entry from the current voice's hierarchical
/// draw-site path.
fn eval_weighted_choice(
    items: &[Expr],
    label: Option<&str>,
    span: Option<Span>,
    env: &PatternEnv,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    let mut pairs: Vec<(f64, &Expr)> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Expr::TupleExpr { items: t } if t.len() == 2 => {
                let weight = eval_numeric_const(&t[0]).unwrap_or(1.0);
                pairs.push((weight, &t[1]));
            }
            other => {
                pairs.push((1.0, other));
            }
        }
    }
    if pairs.is_empty() {
        return Ok((Pattern::empty(""), Ticks::from(env.bars) * env.bar_ticks()));
    }
    let weights = quantize_schedule_weights(
        &pairs.iter().map(|(weight, _)| *weight).collect::<Vec<_>>(),
        "weighted_choice",
        span,
    )?;
    let mass = Mass::weighted(weights.into_iter().zip(0..pairs.len())).map_err(|error| {
        ScheduleError::Distribution {
            op: "weighted_choice".to_owned(),
            detail: error.to_string(),
            span,
        }
    })?;
    let picked = mass.sample(&env.draw_path("weighted_choice", label, span));
    eval_pattern_expr(pairs[picked].1, env)
}

fn quantize_schedule_weights(
    weights: &[f64],
    op: &str,
    span: Option<Span>,
) -> Result<Vec<u64>, ScheduleError> {
    if weights
        .iter()
        .any(|weight| !weight.is_finite() || *weight < 0.0)
    {
        return Err(ScheduleError::Distribution {
            op: op.to_owned(),
            detail: "weights must be non-negative and finite".to_owned(),
            span,
        });
    }
    let total = weights.iter().sum::<f64>();
    if weights.is_empty() || total <= 0.0 || !total.is_finite() {
        return Err(ScheduleError::Distribution {
            op: op.to_owned(),
            detail: "weights must have positive finite total mass".to_owned(),
            span,
        });
    }
    Ok(weights
        .iter()
        .map(|weight| {
            if *weight == 0.0 {
                0
            } else {
                ((*weight / total) * DISTRIBUTION_WEIGHT_GRID)
                    .round()
                    .max(1.0) as u64
            }
        })
        .collect())
}

fn eval_pattern_expr_with_extra_bindings(
    expr: &Expr,
    base: &PatternEnv,
    extra_name: &str,
    pattern: &Pattern<MidiEvent>,
    span: Ticks,
    seed_path: SeedPath,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    let mut bindings = base.bindings.clone();
    bindings.insert(extra_name.to_owned(), (pattern.clone(), span));
    let seed_sites = stochastic_site_spans(expr);
    let env = PatternEnv {
        bindings: &bindings,
        selectors: base.selectors.clone(),
        scan_steps: base.scan_steps,
        registry: base.registry,
        transform_trace: base.transform_trace,
        pitch_bends: base.pitch_bends,
        pitch_gesture_evidence: base.pitch_gesture_evidence,
        distributions: base.distributions,
        markov_chains: base.markov_chains,
        sieves: base.sieves,
        transform_env: base.transform_env,
        long_transforms: base.long_transforms,
        solver_plans: base.solver_plans,
        key: base.key,
        scale: base.scale,
        root: base.root,
        tuning: base.tuning,
        bpm: base.bpm,
        bars: base.bars,
        ppq: base.ppq,
        cycle: base.cycle.clone(),
        channel: base.channel,
        voice_name: base.voice_name.clone(),
        seed_path,
        seed_sites: &seed_sites,
        seed_occurrence: base.seed_occurrence,
    };
    eval_pattern_expr(expr, &env)
}

fn is_distribution_expr(expr: &Expr, distributions: &BTreeMap<String, Mass<i64>>) -> bool {
    match expr {
        Expr::Identifier { name, .. } => distributions.contains_key(name),
        Expr::Call { func, .. } => {
            matches!(func.as_str(), "dist" | "mix" | "condition" | "temper")
        }
        _ => false,
    }
}

fn is_markov_expr(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call { func, .. } if matches!(func.as_str(), "markov_estimate" | "markov_inline")
    )
}

fn is_sieve_expr(expr: &Expr, sieves: &BTreeMap<String, Sieve>) -> bool {
    match expr {
        Expr::Identifier { name, .. } => sieves.contains_key(name),
        Expr::Call { func, .. } => matches!(
            func.as_str(),
            "sieve_class"
                | "sieve_union"
                | "sieve_intersection"
                | "sieve_complement"
                | "sieve_empty"
                | "sieve_full"
        ),
        _ => false,
    }
}

fn eval_sieve_expr(expression: &Expr, sieves: &BTreeMap<String, Sieve>) -> Result<Sieve, String> {
    match expression {
        Expr::Identifier { name, .. } => sieves
            .get(name)
            .cloned()
            .ok_or_else(|| format!("unknown sieve binding `{name}`")),
        Expr::Call { func, args, .. } => match (func.as_str(), args.as_slice()) {
            ("sieve_class", [modulus, shift]) => {
                let modulus = expect_u64(modulus)
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or_else(|| "sieve modulus must fit a positive u32".to_owned())?;
                let shift = expect_u64(shift)
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or_else(|| "sieve shift must fit u32".to_owned())?;
                Sieve::class(modulus, shift).map_err(|error| error.to_string())
            }
            ("sieve_union", [left, right]) => {
                Ok(eval_sieve_expr(left, sieves)?.union(eval_sieve_expr(right, sieves)?))
            }
            ("sieve_intersection", [left, right]) => {
                Ok(eval_sieve_expr(left, sieves)?.intersection(eval_sieve_expr(right, sieves)?))
            }
            ("sieve_complement", [body]) => Ok(eval_sieve_expr(body, sieves)?.complement()),
            ("sieve_empty", []) => Ok(Sieve::Empty),
            ("sieve_full", []) => Ok(Sieve::Full),
            _ => Err(format!("malformed sieve operation `{func}`")),
        },
        other => Err(format!(
            "expected a sieve expression, got {}",
            render_expr(other)
        )),
    }
}

fn markov_pitch(expression: &Expr) -> Result<u8, String> {
    match expression {
        Expr::Number {
            value, is_float, ..
        } if !is_float
            && value.fract() == 0.0
            && value.is_finite()
            && (0.0..=127.0).contains(value) =>
        {
            Ok(*value as u8)
        }
        Expr::PitchAtom { midi, .. } => u8::try_from(*midi)
            .ok()
            .filter(|pitch| *pitch <= 127)
            .ok_or_else(|| format!("pitch {midi} is outside MIDI range")),
        Expr::StringLit { value } | Expr::MiniString { source: value } => {
            let canonical = match value.as_str() {
                "k" => "bd",
                "s" => "sd",
                "h" => "hh",
                other => other,
            };
            crate::mini::drum_pitch(canonical)
                .ok_or_else(|| format!("unknown Markov drum symbol `{value}`"))
        }
        other => Err(format!(
            "expected MIDI pitch or drum symbol, got {}",
            render_expr(other)
        )),
    }
}

fn eval_markov_expr(
    expression: &Expr,
    patterns: &BTreeMap<String, (Pattern<MidiEvent>, Ticks)>,
    voices: &BTreeMap<String, Pattern<MidiEvent>>,
) -> Result<MarkovChain<u8>, String> {
    let Expr::Call { func, args, .. } = expression else {
        return Err("expected a Markov declaration".to_owned());
    };
    let order = args
        .first()
        .and_then(expect_u64)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| "order must be a non-negative platform-sized integer".to_owned())?;
    match (func.as_str(), args.as_slice()) {
        (
            "markov_estimate",
            [
                _,
                Expr::Symbol { name: axis },
                Expr::Identifier { name: voice, .. },
            ],
        ) => {
            if axis != "pitch" {
                return Err(format!(
                    "unsupported estimation axis :{axis}; only :pitch is defined"
                ));
            }
            let pattern = voices
                .get(voice)
                .or_else(|| patterns.get(voice).map(|(pattern, _)| pattern))
                .ok_or_else(|| format!("source voice `{voice}` must be declared earlier"))?;
            let corpus = vec![
                pattern
                    .events()
                    .iter()
                    .map(MidiEvent::pitch)
                    .collect::<Vec<_>>(),
            ];
            let kernel = StochKernel::estimate(order, &corpus, Smoothing::None)
                .map_err(|error| error.to_string())?;
            MarkovChain::new(order, kernel).map_err(|error| error.to_string())
        }
        ("markov_inline", [_, Expr::ListExpr { items: states }]) => {
            if order != 1 {
                return Err(
                    "inline scalar-key tables currently require order 1; use estimation for higher orders"
                        .to_owned(),
                );
            }
            let mut table = BTreeMap::new();
            let mut fallback_weights = BTreeMap::<u8, u64>::new();
            for state in states {
                let Expr::TupleExpr { items } = state else {
                    return Err(
                        "inline table state must be a (state, transitions) tuple".to_owned()
                    );
                };
                let [state_symbol, Expr::ListExpr { items: transitions }] = items.as_slice() else {
                    return Err("inline table state must contain a transition list".to_owned());
                };
                let state_pitch = markov_pitch(state_symbol)?;
                let mut weighted = Vec::with_capacity(transitions.len());
                for transition in transitions {
                    let Expr::TupleExpr { items } = transition else {
                        return Err("transition must be a (symbol, weight) tuple".to_owned());
                    };
                    let [next_symbol, weight_expr] = items.as_slice() else {
                        return Err("transition must contain a symbol and weight".to_owned());
                    };
                    let next = markov_pitch(next_symbol)?;
                    let weight = expect_u64(weight_expr).ok_or_else(|| {
                        "transition weight must be a non-negative integer".to_owned()
                    })?;
                    let total = fallback_weights.entry(next).or_default();
                    *total = total
                        .checked_add(weight)
                        .ok_or_else(|| "transition weight total overflowed".to_owned())?;
                    weighted.push((weight, next));
                }
                let mass = Mass::weighted(weighted).map_err(|error| error.to_string())?;
                if table.insert(vec![state_pitch], mass).is_some() {
                    return Err(format!("duplicate inline state {state_pitch}"));
                }
            }
            let fallback = Mass::weighted(
                fallback_weights
                    .into_iter()
                    .map(|(symbol, weight)| (weight, symbol)),
            )
            .map_err(|error| error.to_string())?;
            MarkovChain::new(order, StochKernel::new(table, fallback))
                .map_err(|error| error.to_string())
        }
        _ => Err("malformed Markov declaration".to_owned()),
    }
}

fn eval_distribution_expr(
    expr: &Expr,
    distributions: &BTreeMap<String, Mass<i64>>,
    sieves: &BTreeMap<String, Sieve>,
) -> Result<Mass<i64>, String> {
    match expr {
        Expr::Identifier { name, .. } => distributions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("unknown distribution binding `{name}`")),
        Expr::Call { func, args, .. } if func == "mix" => {
            let [Expr::ListExpr { items }] = args.as_slice() else {
                return Err("mix expects a list of (weight, distribution) tuples".to_owned());
            };
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                let Expr::TupleExpr { items: tuple } = item else {
                    return Err("mix expects a list of (weight, distribution) tuples".to_owned());
                };
                if tuple.len() != 2 {
                    return Err("mix expects a list of (weight, distribution) tuples".to_owned());
                }
                let weight = eval_numeric_const(&tuple[0])
                    .filter(|value| {
                        value.is_finite()
                            && *value >= 0.0
                            && value.fract() == 0.0
                            && *value <= u64::MAX as f64
                    })
                    .ok_or_else(|| "mix weights must be non-negative integers".to_owned())?
                    as u64;
                let part = eval_distribution_expr(&tuple[1], distributions, sieves)?;
                parts.push((weight, part));
            }
            Mass::mix(&parts).map_err(|error| error.to_string())
        }
        Expr::Call { func, args, .. } if func == "condition" => {
            let [dist_expr, predicate_expr] = args.as_slice() else {
                return Err("condition expects a distribution and predicate".to_owned());
            };
            let dist = eval_distribution_expr(dist_expr, distributions, sieves)?;
            if is_sieve_expr(predicate_expr, sieves) {
                let sieve = eval_sieve_expr(predicate_expr, sieves)?;
                return dist
                    .condition(|value| sieve.contains(*value))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| {
                        "condition by sieve removed all distribution support".to_owned()
                    });
            }
            let Expr::Symbol { name: predicate } = predicate_expr else {
                return Err("condition predicate must be a symbol or sieve".to_owned());
            };
            let selected = match predicate.as_str() {
                "even" => dist.condition(|value| value.rem_euclid(2) == 0),
                "odd" => dist.condition(|value| value.rem_euclid(2) == 1),
                "positive" => dist.condition(|value| *value > 0),
                "nonnegative" => dist.condition(|value| *value >= 0),
                "midi" => dist.condition(|value| (0..=127).contains(value)),
                _ => return Err(format!("unknown distribution predicate :{predicate}")),
            }
            .map_err(|error| error.to_string())?;
            selected.ok_or_else(|| {
                format!("condition by :{predicate} removed all distribution support")
            })
        }
        Expr::Call { func, args, .. } if func == "temper" => {
            let [dist_expr, beta_expr] = args.as_slice() else {
                return Err("temper expects a distribution and non-negative exponent".to_owned());
            };
            let dist = eval_distribution_expr(dist_expr, distributions, sieves)?;
            let beta = eval_numeric_const(beta_expr)
                .filter(|value| value.is_finite() && *value >= 0.0)
                .ok_or_else(|| "temper exponent must be non-negative and finite".to_owned())?;
            if beta > u64::MAX as f64 / TEMPER_BETA_SCALE as f64 {
                return Err("temper exponent is too large".to_owned());
            }
            dist.temper(num_rational::Ratio::new(
                (beta * TEMPER_BETA_SCALE as f64).round() as u64,
                TEMPER_BETA_SCALE,
            ))
            .map_err(|error| error.to_string())
        }
        _ => {
            let env = distributions.iter().fold(
                crate::eval::Env::empty(),
                |env, (name, distribution)| {
                    env.bind(name, crate::eval::Value::Dist(distribution.clone()))
                },
            );
            match crate::eval::eval(&env, expr).map_err(|error| error.to_string())? {
                crate::eval::Value::Dist(dist) => Ok(dist),
                crate::eval::Value::DeferredCondition { .. } => Err(
                    "contextual condition must be resolved by the schedule evaluator".to_owned(),
                ),
                _ => Err("expression did not evaluate to a distribution".to_owned()),
            }
        }
    }
}

fn apply_function(
    name: &str,
    args: &[Expr],
    kwargs: &[crate::ast::KwArg],
    span: Option<Span>,
    env: &PatternEnv,
) -> Result<(Pattern<MidiEvent>, Ticks), ScheduleError> {
    use rand::RngExt;
    match name {
        "pattern" => {
            if args.is_empty()
                || !args
                    .iter()
                    .all(|argument| matches!(argument, Expr::MiniString { .. }))
            {
                return Err(ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "one or more mini-notation bar strings",
                    got: format!("{} args", args.len()),
                });
            }
            let mut pattern = Pattern::empty(env.voice_name.clone());
            for (bar_index, argument) in args.iter().enumerate() {
                let Expr::MiniString { source } = argument else {
                    unreachable!("validated pattern arguments above")
                };
                let options = MiniOptions {
                    duration_bars: 1,
                    bar_ticks: env.bar_ticks(),
                    velocity: 100,
                    channel: env.channel,
                    name: "",
                };
                let bar = parse_mini_in_env(source, &options, env).map_err(|error| {
                    ScheduleError::Mini {
                        voice: env.voice_name.clone(),
                        source: error,
                    }
                })?;
                let offset = Ticks::try_from(bar_index).unwrap_or(Ticks::MAX) * env.bar_ticks();
                pattern = pattern.merge(&bar.shift(offset));
            }
            let span = Ticks::try_from(args.len()).unwrap_or(Ticks::MAX) * env.bar_ticks();
            Ok((pattern, span))
        }
        "punctuation" => {
            let total_span = Ticks::from(env.bars) * env.bar_ticks();
            let call = Expr::Call {
                span: span.unwrap_or_default(),
                func: "punctuate".to_owned(),
                args: args.to_vec(),
                kwargs: kwargs.to_vec(),
            };
            apply_transform(
                &Pattern::empty(env.voice_name.clone()),
                total_span,
                &call,
                env,
            )
        }
        "hits" => {
            let positions = match args.first() {
                Some(Expr::ListExpr { items }) => items,
                other => {
                    return Err(ScheduleError::BadArg {
                        func: name.to_owned(),
                        expected: "a list of 1-based pulse positions",
                        got: render_expr_opt(other),
                    });
                }
            };
            let steps = named_argument(kwargs, "steps")
                .and_then(eval_numeric_const)
                .unwrap_or_else(|| f64::from(env.cycle.pulse_count()))
                .round()
                .clamp(1.0, f64::from(u32::MAX)) as u32;
            let pitch = match named_argument(kwargs, "pitch") {
                Some(Expr::Symbol { name } | Expr::Identifier { name, .. }) => {
                    punctuation_stroke_pitch(name)
                }
                Some(expression) => eval_numeric_const(expression)
                    .and_then(|value| u8::try_from(value.round() as i64).ok()),
                None => Some(36),
            }
            .ok_or_else(|| ScheduleError::BadArg {
                func: name.to_owned(),
                expected: "a MIDI pitch or registered stroke symbol",
                got: named_argument(kwargs, "pitch")
                    .map_or_else(|| "<missing>".to_owned(), render_expr),
            })?;
            let velocity = named_argument(kwargs, "velocity")
                .and_then(eval_numeric_const)
                .unwrap_or(100.0)
                .round()
                .clamp(1.0, 127.0) as u8;
            let total_span = Ticks::from(env.bars) * env.bar_ticks();
            let step_ticks = (total_span / Ticks::from(steps)).max(1);
            let events = positions
                .iter()
                .filter_map(eval_numeric_const)
                .map(|position| position.round() as i64)
                .filter(|position| (1..=i64::from(steps)).contains(position))
                .map(|position| {
                    MidiEvent::new(
                        Ticks::from((position - 1) as i32) * step_ticks,
                        step_ticks,
                        pitch,
                        velocity,
                        env.channel,
                    )
                    .expect("hit constructor validates MIDI fields")
                });
            Ok((
                Pattern::from_events(events, env.voice_name.clone()),
                total_span,
            ))
        }
        "mode_walk" => {
            if args.is_empty() {
                return Err(ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "a modal-frame symbol",
                    got: "0 args".to_owned(),
                });
            }
            let steps = named_argument(kwargs, "steps")
                .and_then(eval_numeric_const)
                .unwrap_or_else(|| f64::from(env.bars.max(1).saturating_mul(16)))
                .round()
                .clamp(1.0, f64::from(u32::MAX)) as u32;
            let pitch = named_argument(kwargs, "start")
                .and_then(|expression| match expression {
                    Expr::PitchAtom { midi, .. } => u8::try_from(*midi).ok(),
                    _ => eval_numeric_const(expression)
                        .and_then(|value| u8::try_from(value.round() as i64).ok()),
                })
                .or_else(|| resolve_pitch_origin(env.root, env.key))
                .ok_or_else(|| ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "`start=...`, `@root`, or `@key`",
                    got: "no pitch origin".to_owned(),
                })?;
            let total_span = Ticks::from(env.bars) * env.bar_ticks();
            let step_ticks = (total_span / Ticks::from(steps)).max(1);
            let skeleton = Pattern::from_events(
                (0..steps).map(|index| {
                    MidiEvent::new(
                        Ticks::from(index) * step_ticks,
                        step_ticks,
                        pitch,
                        100,
                        env.channel,
                    )
                    .expect("mode-walk constructor validates MIDI fields")
                }),
                env.voice_name.clone(),
            );
            let transform_kwargs = kwargs
                .iter()
                .filter(|argument| argument.key != "steps" && argument.key != "start")
                .cloned()
                .collect();
            let call = Expr::Call {
                span: span.unwrap_or_default(),
                func: "mode_walk".to_owned(),
                args: args.to_vec(),
                kwargs: transform_kwargs,
            };
            apply_transform(&skeleton, total_span, &call, env)
        }
        "sieve_rhythm" => {
            let [sieve_expression, unit_expression] = args else {
                return Err(ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "a sieve and rhythmic fraction",
                    got: format!("{} args", args.len()),
                });
            };
            let sieve = eval_sieve_expr(sieve_expression, env.sieves).map_err(|detail| {
                ScheduleError::Sieve {
                    op: name.to_owned(),
                    detail,
                    span,
                }
            })?;
            let unit = eval_numeric_const(unit_expression)
                .filter(|value| value.is_finite() && *value > 0.0)
                .map(|value| (value * f64::from(env.ppq) * 4.0).round() as Ticks)
                .filter(|ticks| *ticks > 0)
                .ok_or_else(|| ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "a positive rhythmic fraction",
                    got: render_expr(unit_expression),
                })?;
            let total_span = Ticks::from(env.bars) * env.bar_ticks();
            let events = sieve
                .onsets_in(TickRange::new(0, total_span), unit)
                .into_iter()
                .map(|tick| {
                    MidiEvent::new(
                        tick,
                        unit.min(total_span.saturating_sub(tick)).max(1),
                        36,
                        100,
                        env.channel,
                    )
                    .expect("sieve realization uses bounded MIDI fields")
                });
            Ok((
                Pattern::from_events(events, env.voice_name.clone()),
                total_span,
            ))
        }
        "sieve_field" => {
            let [sieve_expression, Expr::Symbol { name: carrier }] = args else {
                return Err(ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "a sieve and :pc12",
                    got: args.iter().map(render_expr).collect::<Vec<_>>().join(", "),
                });
            };
            if carrier != "pc12" {
                return Err(ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "the certified :pc12 carrier",
                    got: format!(":{carrier}"),
                });
            }
            let sieve = eval_sieve_expr(sieve_expression, env.sieves).map_err(|detail| {
                ScheduleError::Sieve {
                    op: name.to_owned(),
                    detail,
                    span,
                }
            })?;
            let classes = sieve.pitch_classes::<12>();
            let total_span = Ticks::from(env.bars) * env.bar_ticks();
            if classes.is_empty() {
                return Ok((Pattern::empty(env.voice_name.clone()), total_span));
            }
            let grid = (total_span / Ticks::try_from(classes.len()).unwrap_or(1)).max(1);
            let events = classes.into_iter().enumerate().map(|(index, pitch_class)| {
                MidiEvent::new(
                    Ticks::try_from(index)
                        .unwrap_or(Ticks::MAX)
                        .saturating_mul(grid),
                    grid,
                    60 + pitch_class.value() as u8,
                    100,
                    env.channel,
                )
                .expect("pitch-class sieve realization uses bounded MIDI fields")
            });
            Ok((
                Pattern::from_events(events, env.voice_name.clone()),
                total_span,
            ))
        }
        "markov_unfold" | "markov_stream" => {
            let (chain_expr, init_expr, requested_steps) = match (name, args) {
                ("markov_unfold", [chain, init, steps]) => {
                    let steps = expect_u64(steps)
                        .and_then(|value| usize::try_from(value).ok())
                        .filter(|steps| *steps > 0)
                        .ok_or_else(|| ScheduleError::BadArg {
                            func: name.to_owned(),
                            expected: "a positive step count",
                            got: render_expr(steps),
                        })?;
                    (chain, Some(init), Some(steps))
                }
                ("markov_stream", [chain]) => (chain, None, None),
                ("markov_stream", [chain, init]) => (chain, Some(init), None),
                _ => {
                    return Err(ScheduleError::BadArg {
                        func: name.to_owned(),
                        expected: if name == "markov_unfold" {
                            "chain, initial list, and step count"
                        } else {
                            "chain and optional initial list"
                        },
                        got: format!("{} args", args.len()),
                    });
                }
            };
            let Expr::Identifier {
                name: chain_name, ..
            } = chain_expr
            else {
                return Err(ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "a named Markov chain",
                    got: render_expr(chain_expr),
                });
            };
            let chain = env
                .markov_chains
                .get(chain_name)
                .ok_or_else(|| ScheduleError::Markov {
                    name: chain_name.clone(),
                    detail: "unknown chain binding".to_owned(),
                    span,
                })?;
            let init = match init_expr {
                Some(Expr::ListExpr { items }) => items
                    .iter()
                    .map(markov_pitch)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|detail| ScheduleError::Markov {
                        name: chain_name.clone(),
                        detail,
                        span,
                    })?,
                Some(other) => {
                    return Err(ScheduleError::BadArg {
                        func: name.to_owned(),
                        expected: "an initial symbol list",
                        got: render_expr(other),
                    });
                }
                None => chain.initial_state().map(<[u8]>::to_vec).ok_or_else(|| {
                    ScheduleError::Markov {
                        name: chain_name.clone(),
                        detail: "chain has no explicit state to use as an initial window"
                            .to_owned(),
                        span,
                    }
                })?,
            };
            let total_span = Ticks::from(env.bars) * env.bar_ticks();
            let steps = requested_steps.unwrap_or_else(|| {
                usize::try_from(env.bars.max(1))
                    .unwrap_or(1)
                    .saturating_mul(16)
            });
            let symbols = if name == "markov_stream" {
                let grid = (total_span / Ticks::try_from(steps).unwrap_or(1)).max(1);
                let channel = env.channel;
                let stream = chain
                    .stream(init, env.draw_path(name, None, span), move |pitch| {
                        MidiEvent::new(0, grid, *pitch, 100, channel)
                            .expect("Markov realization clamps MIDI fields")
                    })
                    .map_err(|error| ScheduleError::Markov {
                        name: chain_name.clone(),
                        detail: error.to_string(),
                        span,
                    })?;
                let events = stream.take(total_span);
                return Ok((Pattern::from_events(events, chain_name), total_span));
            } else if steps <= init.len() {
                init[..steps].to_vec()
            } else {
                chain
                    .unfold(
                        init.clone(),
                        steps - init.len(),
                        &env.draw_path(name, None, span),
                    )
                    .map_err(|error| ScheduleError::Markov {
                        name: chain_name.clone(),
                        detail: error.to_string(),
                        span,
                    })?
            };
            let grid = (total_span / Ticks::try_from(symbols.len()).unwrap_or(1)).max(1);
            let events = symbols.into_iter().enumerate().map(|(index, pitch)| {
                MidiEvent::new(
                    Ticks::try_from(index)
                        .unwrap_or(Ticks::MAX)
                        .saturating_mul(grid),
                    grid,
                    pitch,
                    100,
                    env.channel,
                )
                .expect("Markov realization clamps MIDI fields")
            });
            Ok((Pattern::from_events(events, chain_name), total_span))
        }
        "draw" => {
            let [dist_expr] = args else {
                return Err(ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "draw distribution",
                    got: format!("{} args", args.len()),
                });
            };
            let dist = eval_distribution_expr(dist_expr, env.distributions, env.sieves).map_err(
                |detail| ScheduleError::Distribution {
                    op: "draw".to_owned(),
                    detail,
                    span,
                },
            )?;
            let pitch = dist.sample(&env.draw_path("draw", None, span));
            let pitch = u8::try_from(pitch)
                .ok()
                .filter(|pitch| *pitch <= 127)
                .ok_or_else(|| ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "distribution supported on MIDI pitches 0..=127",
                    got: pitch.to_string(),
                })?;
            let duration = Ticks::from(env.bars) * env.bar_ticks();
            let event = MidiEvent::new(Ticks::from(0), duration, pitch, 100, env.channel).map_err(
                |error| ScheduleError::Distribution {
                    op: "draw".to_owned(),
                    detail: error.to_string(),
                    span,
                },
            )?;
            Ok((
                Pattern::from_events(std::iter::once(event), "draw"),
                duration,
            ))
        }
        "rest" => {
            let bars = expect_i32(args.first(), name)?;
            let span = Ticks::from(bars) * env.bar_ticks();
            Ok((Pattern::empty(""), span))
        }
        "mini" => {
            let source = match args.first() {
                Some(Expr::MiniString { source }) => source.clone(),
                other => {
                    return Err(ScheduleError::BadArg {
                        func: name.to_owned(),
                        expected: "mini-notation string",
                        got: render_expr_opt(other),
                    });
                }
            };
            let opts = MiniOptions {
                duration_bars: 1,
                bar_ticks: env.bar_ticks(),
                velocity: 100,
                channel: env.channel,
                name: "",
            };
            let pattern =
                parse_mini_in_env(&source, &opts, env).map_err(|e| ScheduleError::Mini {
                    voice: env.voice_name.clone(),
                    source: e,
                })?;
            Ok((pattern, env.bar_ticks()))
        }
        "random" => {
            // `random([lo, hi])` picks one element from a list with
            // uniform probability, seeded from the enclosing voice's
            // draw-site path. Argument-less form: `random()` returns an empty
            // pattern (a *value* random would need a different
            // return type; the pattern-typed evaluator picks an
            // empty span). Two-arg form: `random(lo, hi)` picks one
            // expression at random from a list literal.
            //
            // The canonical form the grammar emits is
            //   `random [ "60 62 64", "60 64 67" ]`
            // which is `Expr::Call { func: "random", args: [List{..}] }`.
            // Single-list form: pick uniformly from list items.
            let (label, args) = stochastic_label(args, kwargs);
            let mut rng = env.draw_path("random", label, span).rng();
            if args.len() == 1
                && let Expr::ListExpr { items } = &args[0]
            {
                let count = items.len().max(1);
                let pick = (rng.random::<f64>() * count as f64) as usize;
                let pick = pick.min(count - 1);
                return eval_pattern_expr(&items[pick], env);
            }
            // Multi-arg form: treat positional args as the choice set.
            if !args.is_empty() {
                let pick = (rng.random::<f64>() * args.len() as f64) as usize;
                let pick = pick.min(args.len() - 1);
                return eval_pattern_expr(&args[pick], env);
            }
            Ok((Pattern::empty(""), Ticks::from(env.bars) * env.bar_ticks()))
        }
        "bar" if matches!(args.first(), Some(Expr::MiniString { .. })) => {
            let Expr::MiniString { source } = &args[0] else {
                unreachable!("guard validates bar mini string")
            };
            let options = MiniOptions {
                duration_bars: 1,
                bar_ticks: env.bar_ticks(),
                velocity: 100,
                channel: env.channel,
                name: "",
            };
            let pattern =
                parse_mini_in_env(source, &options, env).map_err(|error| ScheduleError::Mini {
                    voice: env.voice_name.clone(),
                    source: error,
                })?;
            Ok((pattern, env.bar_ticks()))
        }
        "bar" | "beat" | "tick" => {
            // Trigger-source constructors. Used as cue-trigger
            // bodies: `cue 'A' = bar(64)` fires the cue at the
            // start of bar 64. The constructed pattern is a single
            // tick-zero MidiEvent placed at the requested tick;
            // the audio thread's cue watcher dispatches the
            // matching `on cue 'A'` handler when the event fires.
            let n = i64::from(expect_i32(args.first(), name)?);
            let tick = match name {
                "bar" => Ticks::from(n as i32) * env.bar_ticks(),
                "beat" => Ticks::from(n as i32) * env.beat_ticks(),
                "tick" => Ticks::from(n as i32),
                _ => unreachable!(),
            };
            let ev = MidiEvent::new(tick, Ticks::from(1), 60, 100, env.channel).map_err(|_| {
                ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "non-negative tick / bar / beat",
                    got: n.to_string(),
                }
            })?;
            let span = (tick + Ticks::from(1)).max(env.bar_ticks());
            Ok((
                Pattern::from_events(std::iter::once(ev), name.to_owned()),
                span,
            ))
        }
        "probability" => {
            // `probability(p, body)` evaluates `body` with probability
            // `p` (clamped to `[0, 1]`); otherwise returns an empty
            // pattern of the same span as `body` would have produced.
            // The Bernoulli draw is seeded from the voice's draw-site path.
            let (label, args) = stochastic_label(args, kwargs);
            if args.len() < 2 {
                return Err(ScheduleError::BadArg {
                    func: name.to_owned(),
                    expected: "probability(p, body)",
                    got: format!("{} args", args.len()),
                });
            }
            let p = eval_numeric_const(&args[0]).unwrap_or(0.0).clamp(0.0, 1.0);
            let true_weight = (p * PROBABILITY_WEIGHT_GRID as f64).round() as u64;
            let false_weight = PROBABILITY_WEIGHT_GRID.saturating_sub(true_weight);
            let bernoulli =
                Mass::weighted([(false_weight, false), (true_weight, true)]).map_err(|error| {
                    ScheduleError::Distribution {
                        op: "probability".to_owned(),
                        detail: error.to_string(),
                        span,
                    }
                })?;
            if bernoulli.sample(&env.draw_path("probability", label, span)) {
                eval_pattern_expr(&args[1], env)
            } else {
                let (_, span) = eval_pattern_expr(&args[1], env)?;
                Ok((Pattern::empty(""), span))
            }
        }
        other => Err(ScheduleError::UnknownFunction {
            name: other.to_owned(),
            span,
        }),
    }
}

fn stochastic_label<'a>(
    args: &'a [Expr],
    kwargs: &'a [crate::ast::KwArg],
) -> (Option<&'a str>, &'a [Expr]) {
    if let Some(Expr::Symbol { name }) = args.first() {
        return (Some(name.as_str()), &args[1..]);
    }
    let label = kwargs
        .iter()
        .find(|kw| kw.key == "label")
        .and_then(|kw| match &kw.value {
            Expr::Symbol { name }
            | Expr::Identifier { name, .. }
            | Expr::StringLit { value: name } => Some(name.as_str()),
            _ => None,
        });
    (label, args)
}

fn expect_i32(arg: Option<&Expr>, func: &str) -> Result<i32, ScheduleError> {
    let Some(expr) = arg else {
        return Err(ScheduleError::BadArg {
            func: func.to_owned(),
            expected: "integer",
            got: "<missing>".to_owned(),
        });
    };
    // Constant-fold arithmetic so `transpose(7 + 5)`, `octave(-2)`,
    // `repeat(2 * 4)` work as expected.
    let empty = BTreeMap::new();
    if let Some(v) = eval_numeric_top(expr, &empty) {
        return Ok(v as i32);
    }
    Err(ScheduleError::BadArg {
        func: func.to_owned(),
        expected: "integer",
        got: render_expr(expr),
    })
}

fn render_expr_opt(arg: Option<&Expr>) -> String {
    arg.map_or_else(|| "<missing>".to_owned(), render_expr)
}

/// Walk a parsed Program and materialise every mini-string voice
/// into a `Pattern<MidiEvent>` keyed by voice name; collect every section binding
/// into a `SectionPlan`; pick up `@bpm` / `@ppq` directives along the
/// way. Other top-level statements (theory, bus, device, surface,
/// mapping, transform, let, import, export, module, cue, on_cue,
/// constraint, zoom, hook, album, macro, mod, send, scene, improv)
/// are recorded only insofar as they affect downstream voice/section
/// rendering, so they are visible but skipped.
/// Materialise a `Program` into a `Schedule` via the unified
/// Term/Handler pipeline.
///
/// Internally constructs a single `Term` perform of
/// `EffectFamily::Sched / schedule_program` and drives it through
/// [`crate::handlers::DslSchedHandler`]. The Handler is the
/// canonical execution path; this function is its only entry point
/// from outside `neume-dsl`.
pub fn schedule(prog: &Program) -> Result<Schedule, ScheduleError> {
    let registry = neume_pattern_transform::default_registry();
    schedule_with_registry(prog, &registry)
}

/// Materialise a program using a caller-supplied transform registry.
///
/// This is the extension-aware scheduling entry point. Registry transforms are
/// dispatched before source-defined short and long transform fallbacks.
pub fn schedule_with_registry(
    prog: &Program,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
) -> Result<Schedule, ScheduleError> {
    schedule_with_prepared(prog, registry, &PreparedMaterializations::empty())
}

/// Elaborate, realize, materialize, and then schedule one program.
///
/// This is the typed structural scheduling boundary. Package selection and
/// type checking finish before the injected realizer runs; the ordinary
/// scheduler then sees only validated generic event patterns.
pub fn schedule_with_realization(
    prog: &Program,
    packages: &neume_package::RegistrySnapshot,
    realization: &dyn StructuralRealizationBoundary,
) -> Result<Schedule, ScheduleError> {
    let registry = neume_pattern_transform::default_registry();
    schedule_with_realization_and_registry(prog, packages, realization, &registry)
}

/// Typed structural scheduling with an explicit generic pattern registry.
pub fn schedule_with_realization_and_registry(
    prog: &Program,
    packages: &neume_package::RegistrySnapshot,
    realization: &dyn StructuralRealizationBoundary,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
) -> Result<Schedule, ScheduleError> {
    schedule_with_runtime_providers(
        prog,
        packages,
        realization,
        registry,
        &crate::runtime_providers::EMPTY_PROVIDERS,
    )
}

/// Prepare and schedule with the runtime handlers explicitly attached by the host.
pub fn schedule_with_runtime_providers(
    prog: &Program,
    packages: &neume_package::RegistrySnapshot,
    realization: &dyn StructuralRealizationBoundary,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
    providers: &crate::RuntimeProviders,
) -> Result<Schedule, ScheduleError> {
    let prepared = prepare_materializations(prog, packages, realization, providers)?;
    schedule_with_prepared(prog, registry, &prepared)
}

fn schedule_with_prepared(
    prog: &Program,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
    prepared: &PreparedMaterializations,
) -> Result<Schedule, ScheduleError> {
    use neume_effect::{Effect, EffectFamily, Term, run};
    use panproto_gat::ModelValue;

    let mut handler = crate::handlers::DslSchedHandler::with_registry_and_materializations(
        prog, registry, prepared,
    );
    let term: Term<()> = Term::perform(
        Effect::new(EffectFamily::Sched, "schedule_program", ModelValue::Null),
        |_| (),
    );
    match run(term, &mut handler) {
        Ok(()) => handler
            .last_schedule
            .take()
            .ok_or_else(|| ScheduleError::Internal {
                detail: "DslSchedHandler returned Ok but produced no schedule".to_owned(),
            }),
        Err(_) => handler.last_error.take().map_or_else(
            || {
                Err(ScheduleError::Internal {
                    detail: "DslSchedHandler returned Err with no captured ScheduleError".into(),
                })
            },
            Err,
        ),
    }
}

/// Materialise a program and retain the ordered semantic render trace.
pub fn schedule_traced(prog: &Program) -> Result<TracedSchedule, ScheduleError> {
    let registry = neume_pattern_transform::default_registry();
    schedule_traced_with_registry(prog, &registry)
}

/// Materialise and trace a program using a caller-supplied transform registry.
pub fn schedule_traced_with_registry(
    prog: &Program,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
) -> Result<TracedSchedule, ScheduleError> {
    schedule_impl_traced_with_registry(prog, registry, &PreparedMaterializations::empty())
}

/// Elaborate, realize, materialize, and schedule while retaining render traces.
pub fn schedule_traced_with_realization(
    prog: &Program,
    packages: &neume_package::RegistrySnapshot,
    realization: &dyn StructuralRealizationBoundary,
) -> Result<TracedSchedule, ScheduleError> {
    let registry = neume_pattern_transform::default_registry();
    schedule_traced_with_realization_and_registry(prog, packages, realization, &registry)
}

/// Typed structural traced scheduling with an explicit pattern registry.
pub fn schedule_traced_with_realization_and_registry(
    prog: &Program,
    packages: &neume_package::RegistrySnapshot,
    realization: &dyn StructuralRealizationBoundary,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
) -> Result<TracedSchedule, ScheduleError> {
    schedule_traced_with_runtime_providers(
        prog,
        packages,
        realization,
        registry,
        &crate::runtime_providers::EMPTY_PROVIDERS,
    )
}

/// Prepare and trace a schedule with the runtime handlers attached by the host.
pub fn schedule_traced_with_runtime_providers(
    prog: &Program,
    packages: &neume_package::RegistrySnapshot,
    realization: &dyn StructuralRealizationBoundary,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
    providers: &crate::RuntimeProviders,
) -> Result<TracedSchedule, ScheduleError> {
    let prepared = prepare_materializations(prog, packages, realization, providers)?;
    schedule_impl_traced_with_registry(prog, registry, &prepared)
}

fn prepare_materializations(
    prog: &Program,
    packages: &neume_package::RegistrySnapshot,
    realization: &dyn StructuralRealizationBoundary,
    providers: &crate::RuntimeProviders,
) -> Result<PreparedMaterializations, ScheduleError> {
    let expanded = crate::Compiler::new(packages)
        .with_runtime_providers(providers)
        .elaborate(prog)
        .map_err(elaboration_failure)?;
    expanded.require_complete().map_err(elaboration_failure)?;
    let materializations = realization
        .realize(&expanded)
        .map_err(|detail| ScheduleError::StructuralRealization { detail })?;
    PreparedMaterializations::prepare(&expanded, materializations, providers)
}

pub(crate) fn elaboration_failure(diagnostics: Vec<crate::CompileDiagnostic>) -> ScheduleError {
    let summary = diagnostics
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    ScheduleError::Elaboration {
        summary,
        diagnostics,
    }
}

fn needs_package_free_elaboration(program: &Program) -> bool {
    fn has_invocation(expr: &Expr) -> bool {
        matches!(expr, Expr::Invoke { .. } | Expr::WithInstance { .. })
            || matches!(expr, Expr::Perform { op, .. } if op.contains('.'))
            || matches!(expr, Expr::Call { func, .. } if matches!(func.as_str(), "handle" | "mask") || crate::elaborate::is_lens_call(func))
            || crate::transform_checks::expr_children(expr)
                .into_iter()
                .any(has_invocation)
    }
    let standalone = !program
        .statements
        .iter()
        .any(|stmt| matches!(stmt, Stmt::UseDecl(_)));
    program.statements.iter().any(|stmt| {
        crate::elaborate::has_checked_declaration(stmt)
            || match stmt {
                Stmt::ModuleSignatureDecl { .. }
                | Stmt::ModuleApplyDecl { .. }
                | Stmt::ModuleDecl {
                    signature: Some(_), ..
                } => true,
                Stmt::ValueDecl { value, .. } => {
                    standalone || crate::elaborate::expr_has_hole(value)
                }
                Stmt::VoiceDecl { body, .. }
                | Stmt::OnCueDecl { body, .. }
                | Stmt::InlineVoiceDecl { body, .. }
                | Stmt::LetDecl { value: body, .. } => {
                    has_invocation(body) || crate::elaborate::score_has_hole(stmt)
                }
                _ => crate::elaborate::score_has_hole(stmt),
            }
    })
}

/// Direct interpreter for `schedule`. Called by
/// [`crate::handlers::DslSchedHandler`]; never invoked directly
/// from outside `neume-dsl` (use [`schedule`] instead).
pub(crate) fn schedule_impl(prog: &Program) -> Result<Schedule, ScheduleError> {
    let registry = neume_pattern_transform::default_registry();
    schedule_impl_with_registry(prog, &registry)
}

/// Direct scheduler interpreter with an explicit transform registry.
pub(crate) fn schedule_impl_with_registry(
    prog: &Program,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
) -> Result<Schedule, ScheduleError> {
    schedule_impl_with_registry_and_materializations(
        prog,
        registry,
        &PreparedMaterializations::empty(),
    )
}

pub(crate) fn schedule_impl_with_registry_and_materializations(
    prog: &Program,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
    materializations: &PreparedMaterializations,
) -> Result<Schedule, ScheduleError> {
    schedule_impl_traced_with_registry(prog, registry, materializations)
        .map(|traced| traced.schedule)
}

fn schedule_impl_traced_with_registry(
    prog: &Program,
    registry: &neume_pattern_transform::registry::PatternTransformRegistry,
    materializations: &PreparedMaterializations,
) -> Result<TracedSchedule, ScheduleError> {
    let prepared;
    let materializations = if !materializations.has_elaboration()
        && needs_package_free_elaboration(prog)
    {
        let registry = neume_package::PackageRegistry::new(
            neume_package::RegistryId::new("neume.dsl.source").expect("fixed registry key"),
        );
        let expanded = crate::elaborate(prog, &registry.snapshot()).map_err(elaboration_failure)?;
        expanded.require_complete().map_err(elaboration_failure)?;
        prepared = PreparedMaterializations::prepare(
            &expanded,
            Vec::new(),
            &crate::runtime_providers::EMPTY_PROVIDERS,
        )?;
        &prepared
    } else {
        materializations
    };
    let desugared = crate::desugar::desugar_program(prog);
    let prog = &desugared;
    let schema_colimits = prog
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::ModuleDecl { extends, .. } if extends.len() > 1 => Some(SchemaColimitTrace {
                inputs: extends.clone(),
                policy: None,
            }),
            _ => None,
        })
        .collect();
    crate::theory_check::check_theory_decls(prog)?;
    crate::theory_check::check_module_pushouts(prog)?;
    crate::theory_check::check_program_theory(prog, "schedule")?;
    crate::transform_checks::check_transform_declarations(prog)?;
    crate::kernel::check_kernels(prog)?;
    crate::constraint_check::check_constraints(prog)?;
    crate::module_merge::check_parametric_modules(prog)?;
    // Module body lifting precedes macro expansion so a module's
    // exported `let`-binding becomes available to any caller in the
    // host scope. The lifted decls participate in macro expansion
    // and pattern eval just like top-level decls.
    let merged = crate::module_merge::merge_modules(prog);
    // Macro expansion runs after structural checks but before pattern
    // evaluation so the rest of `schedule()` only ever sees
    // already-expanded expression trees.
    let expanded = crate::macros::expand_macros(&merged)?;
    let prog = &expanded;
    let buses = resolve_buses(prog).map_err(ScheduleError::BusProjection)?;
    let transform_names: BTreeSet<&str> = prog
        .statements
        .iter()
        .filter_map(|stmt| {
            if let Stmt::TransformDecl { name, .. } = stmt {
                Some(name.as_str())
            } else {
                None
            }
        })
        .collect();
    for (name, bus) in &buses {
        for step in &bus.transforms {
            let (operation, _, _) = stage_call(step).expect("validated bus pipe stage");
            if operation != "compose"
                && registry.get(operation).is_none()
                && !transform_names.contains(operation)
            {
                return Err(ScheduleError::BusProjection(BusProjectionError {
                    bus: name.clone(),
                    detail: format!("unknown pattern transform '{operation}'"),
                    span: step.span().unwrap_or_default(),
                }));
            }
        }
    }
    let mut bpm = DEFAULT_BPM;
    let mut ppq = DEFAULT_PPQ;
    let mut bars_per_voice: u32 = 1;
    let mut voices: BTreeMap<String, Pattern<MidiEvent>> = BTreeMap::new();
    let mut pitched_voices = BTreeSet::<String>::new();
    let mut solver_plans: BTreeMap<String, neume_solve::SearchPlan> = BTreeMap::new();
    let mut sections: Vec<SectionPlan> = Vec::new();
    let mut key = String::new();
    let mut scale = String::new();
    let mut tuning: Option<String> = None;
    let mut meter: Option<(u32, u32)> = None;
    let mut cycle = standard_cycle(ppq);
    let mut root_seed = 0_u64;
    let mut swing: Option<f64> = None;
    let mut root = String::new();
    let mut title = String::new();
    let mut composer = String::new();
    let mut album = String::new();
    let mut selectors = materializations.selector_env();
    // Pattern<MidiEvent> environment: every `let` that evaluates to a pattern is
    // stored here together with its declared span (ticks). Voice
    // bodies look up these bindings, allowing the user to compose a
    // fugue (or any other multi-voice form) from named subjects and
    // countersubjects via `>>`, `||`, and `|>`.
    let scheduled_materializations = materializations.bindings().clone();
    let mut bindings: BTreeMap<String, (Pattern<MidiEvent>, Ticks)> = scheduled_materializations
        .iter()
        .map(|(name, materialization)| {
            let pattern = materialization.pattern().clone();
            let span = pattern.duration_ticks().max(1);
            (name.clone(), (pattern, span))
        })
        .collect();
    // Exact finite-distribution bindings live beside, rather than inside, the
    // pattern map because `Mass<i64>` is a value-level abstraction. `draw`
    // bridges the two at a deterministic SeedPath site.
    let mut distributions: BTreeMap<String, Mass<i64>> = BTreeMap::new();
    // Named Markov chains are value-level stochastic programs. They are
    // estimated or decoded when their declaration is encountered and consumed
    // by later `unfold`/`stream` voice expressions.
    let mut markov_chains: BTreeMap<String, MarkovChain<u8>> = BTreeMap::new();
    // Residue-class expressions remain value-level until a rhythm, field, or
    // distribution condition interprets them.
    let mut sieves: BTreeMap<String, Sieve> = BTreeMap::new();
    // User-defined transform bindings: every `transform name = body` registers
    // its body here. When `apply_transform` sees an unknown transform name, it
    // falls back to evaluating the stored body with `__in__` bound
    // to the input pattern.
    let mut transform_env: BTreeMap<String, Expr> = BTreeMap::new();
    // Long-form transform rules: each entry is the list of `(lhs, rhs)`
    // pairs declared in a `transform name : src -> tgt where ...` block.
    // `apply_transform` rewrites pitch atoms by source-equivalence when a
    // piped pattern resolves to a long-form transform.
    let mut long_transforms: BTreeMap<String, Vec<(Expr, Expr)>> = BTreeMap::new();
    // `on cue 'name': body` handlers. Stored as merged patterns
    // keyed by cue name; firing a cue at runtime schedules the
    // pattern at the current transport tick.
    let mut cues: BTreeMap<String, CueBody> = BTreeMap::new();
    let mut live_solvers: BTreeMap<String, LiveSolverDescriptor> = BTreeMap::new();
    // `cue 'name' = trigger` declarations. Same pre-evaluation as
    // `on cue` handlers, but the resulting pattern is the *trigger*
    // (a clock-driven pulse stream) rather than the *response*.
    let mut cue_triggers: BTreeMap<String, Pattern<MidiEvent>> = BTreeMap::new();
    let mut automations: BTreeMap<String, AutomationPlan> = BTreeMap::new();
    let mut modulations: BTreeMap<String, ModulationPlan> = BTreeMap::new();
    let transform_trace = RefCell::new(Vec::new());
    let pitch_bends = RefCell::new(BTreeMap::<String, Pattern<PitchBendEvent>>::new());
    let pitch_gesture_evidence = RefCell::new(BTreeMap::<String, Vec<PitchGestureEvidence>>::new());
    for stmt in &prog.statements {
        match stmt {
            Stmt::SolverDecl { name, plan, .. } => {
                solver_plans.insert(name.clone(), plan.clone());
            }
            Stmt::Directive {
                name, value, span, ..
            } => match name.as_str() {
                "@bpm" => {
                    bpm = expect_positive_f64(value).ok_or_else(|| ScheduleError::BadBpm {
                        got: render_expr(value),
                    })?;
                }
                "@ppq" => {
                    let next_ppq =
                        expect_positive_u32(value).ok_or_else(|| ScheduleError::BadPpq {
                            got: render_expr(value),
                        })?;
                    cycle = rescale_cycle(&cycle, ppq, next_ppq).map_err(|_| {
                        ScheduleError::BadPpq {
                            got: render_expr(value),
                        }
                    })?;
                    ppq = next_ppq;
                }
                "@bars" => {
                    bars_per_voice =
                        expect_positive_u32(value).ok_or_else(|| ScheduleError::BadPpq {
                            got: render_expr(value),
                        })?;
                }
                "@seed" => {
                    root_seed = expect_u64(value).ok_or_else(|| ScheduleError::BadSeed {
                        got: render_expr(value),
                    })?;
                }
                "@key" => key = expect_string(value).unwrap_or_default(),
                "@scale" => {
                    let scale_name = expect_string(value).unwrap_or_else(|| render_expr(value));
                    let registry_name = match scale_name.as_str() {
                        "major" => "ionian",
                        "minor" => "aeolian",
                        other => other,
                    };
                    if neume_genres::modal_frame(registry_name).is_none()
                        && neume_genres::modal_frame_for_recipe(registry_name).is_none()
                    {
                        return Err(ScheduleError::UnknownScale {
                            name: scale_name,
                            span: Some(*span),
                        });
                    }
                    registry_name.clone_into(&mut scale);
                }
                "@tuning" => {
                    let tuning_name = expect_string(value).unwrap_or_else(|| render_expr(value));
                    if neume_synth::TuningTable::named(&tuning_name).is_none() {
                        return Err(ScheduleError::UnknownTuning {
                            name: tuning_name,
                            span: Some(*span),
                        });
                    }
                    tuning = Some(tuning_name);
                }
                "@root" => root = expect_string(value).unwrap_or_default(),
                "@meter" => {
                    let (groups, d) =
                        expect_meter(value).ok_or_else(|| ScheduleError::BadMeter {
                            got: render_expr(value),
                        })?;
                    let n = groups
                        .iter()
                        .try_fold(0_u32, |sum, group| sum.checked_add(*group))
                        .ok_or_else(|| ScheduleError::BadMeter {
                            got: render_expr(value),
                        })?;
                    cycle = meter_cycle(groups, d, ppq).map_err(|_| ScheduleError::BadMeter {
                        got: render_expr(value),
                    })?;
                    meter = Some((n, d));
                }
                "@cycle" => {
                    let name = expect_string(value).unwrap_or_else(|| render_expr(value));
                    let (resolved, beat_unit) = neume_recipe::cycle_form_from_rhythm_recipe_at_ppq(
                        &name, ppq,
                    )
                    .map_err(|_| ScheduleError::UnknownRecipe {
                        axis: "rhythm".to_owned(),
                        recipe: name,
                        span: Some(*span),
                    })?;
                    cycle = resolved;
                    meter = Some((cycle.pulse_count(), beat_unit));
                }
                "@swing" => {
                    if let Some(v) = expect_f64(value) {
                        swing = Some(v);
                    }
                }
                "@title" => title = expect_string(value).unwrap_or_default(),
                "@composer" => composer = expect_string(value).unwrap_or_default(),
                "@album" => album = expect_string(value).unwrap_or_default(),
                _ => {}
            },
            Stmt::LetDecl { name, .. } if scheduled_materializations.contains_key(name) => {
                // A validated structural plan is the executable meaning of this
                // binding. Re-entering the generic pattern evaluator would both
                // discard its realization provenance and require that evaluator
                // to understand the package-specific source expression.
            }
            Stmt::LetDecl {
                name, value, span, ..
            } => {
                if is_sieve_expr(value, &sieves) {
                    let sieve =
                        eval_sieve_expr(value, &sieves).map_err(|detail| ScheduleError::Sieve {
                            op: name.clone(),
                            detail,
                            span: Some(*span),
                        })?;
                    sieves.insert(name.clone(), sieve);
                    continue;
                }
                if is_markov_expr(value) {
                    let chain = eval_markov_expr(value, &bindings, &voices).map_err(|detail| {
                        ScheduleError::Markov {
                            name: name.clone(),
                            detail,
                            span: Some(*span),
                        }
                    })?;
                    markov_chains.insert(name.clone(), chain);
                    continue;
                }
                if is_distribution_expr(value, &distributions) {
                    let mass = eval_distribution_expr(value, &distributions, &sieves).map_err(
                        |error| ScheduleError::Distribution {
                            op: name.clone(),
                            detail: error.clone(),
                            span: Some(*span),
                        },
                    )?;
                    distributions.insert(name.clone(), mass);
                    continue;
                }
                if crate::eval::is_selector_binding(&selectors, value) {
                    let value =
                        crate::eval::eval_selector(&selectors, value).map_err(|source| {
                            ScheduleError::PatternSelection {
                                voice: name.clone(),
                                source,
                            }
                        })?;
                    selectors = selectors.bind(name, value);
                    continue;
                }
                let seed_occurrence = Cell::new(0);
                let seed_sites = stochastic_site_spans(value);
                let env = PatternEnv {
                    bindings: &bindings,
                    selectors: selectors.clone(),
                    scan_steps: None,
                    registry,
                    transform_trace: &transform_trace,
                    pitch_bends: &pitch_bends,
                    pitch_gesture_evidence: &pitch_gesture_evidence,
                    distributions: &distributions,
                    markov_chains: &markov_chains,
                    sieves: &sieves,
                    transform_env: &transform_env,
                    long_transforms: &long_transforms,
                    solver_plans: &solver_plans,
                    key: &key,
                    scale: &scale,
                    root: &root,
                    tuning: tuning.as_deref(),
                    bpm,
                    bars: bars_per_voice.max(1),
                    ppq,
                    cycle: cycle.clone(),
                    channel: 0,
                    voice_name: name.clone(),
                    seed_path: voice_seed_path(root_seed, name),
                    seed_sites: &seed_sites,
                    seed_occurrence: &seed_occurrence,
                };
                let (pattern, span) = eval_pattern_expr(value, &env)?;
                bindings.insert(name.clone(), (pattern, span));
            }
            Stmt::TransformDecl {
                name,
                body: crate::ast::TransformBody::Short { expr },
                ..
            } => {
                transform_env.insert(name.clone(), expr.clone());
            }
            Stmt::TransformDecl {
                name,
                body: crate::ast::TransformBody::Long { rules, .. },
                ..
            } => {
                long_transforms.insert(
                    name.clone(),
                    rules
                        .iter()
                        .map(|r| (r.lhs.clone(), r.rhs.clone()))
                        .collect(),
                );
            }
            Stmt::CueDecl { name, trigger, .. } => {
                let seed_occurrence = Cell::new(0);
                let seed_sites = stochastic_site_spans(trigger);
                let voice_name = format!("cue-trigger:{name}");
                let env = PatternEnv {
                    bindings: &bindings,
                    selectors: selectors.clone(),
                    scan_steps: None,
                    registry,
                    transform_trace: &transform_trace,
                    pitch_bends: &pitch_bends,
                    pitch_gesture_evidence: &pitch_gesture_evidence,
                    distributions: &distributions,
                    markov_chains: &markov_chains,
                    sieves: &sieves,
                    transform_env: &transform_env,
                    long_transforms: &long_transforms,
                    solver_plans: &solver_plans,
                    key: &key,
                    scale: &scale,
                    root: &root,
                    tuning: tuning.as_deref(),
                    bpm,
                    bars: bars_per_voice.max(1),
                    ppq,
                    cycle: cycle.clone(),
                    channel: 0,
                    seed_path: voice_seed_path(root_seed, &voice_name),
                    voice_name,
                    seed_sites: &seed_sites,
                    seed_occurrence: &seed_occurrence,
                };
                // The trigger expression must evaluate to a pattern;
                // forms that don't (numbers, identifiers without
                // patterns, etc.) surface as UnschedulableVoiceBody.
                let (pattern, _span) = eval_pattern_expr(trigger, &env)?;
                cue_triggers.insert(name.clone(), pattern);
            }
            Stmt::OnCueDecl { name, body, .. } => {
                if let Some(command) = solver_cue_command(name, body, prog)? {
                    let next = CueBody::Solver(command);
                    cues.entry(name.clone())
                        .and_modify(|existing| *existing = existing.clone().merge(next.clone()))
                        .or_insert(next);
                    continue;
                }
                let seed_occurrence = Cell::new(0);
                let seed_sites = stochastic_site_spans(body);
                let voice_name = format!("cue:{name}");
                let env = PatternEnv {
                    bindings: &bindings,
                    selectors: selectors.clone(),
                    scan_steps: None,
                    registry,
                    transform_trace: &transform_trace,
                    pitch_bends: &pitch_bends,
                    pitch_gesture_evidence: &pitch_gesture_evidence,
                    distributions: &distributions,
                    markov_chains: &markov_chains,
                    sieves: &sieves,
                    transform_env: &transform_env,
                    long_transforms: &long_transforms,
                    solver_plans: &solver_plans,
                    key: &key,
                    scale: &scale,
                    root: &root,
                    tuning: tuning.as_deref(),
                    bpm,
                    bars: bars_per_voice.max(1),
                    ppq,
                    cycle: cycle.clone(),
                    channel: 0,
                    seed_path: voice_seed_path(root_seed, &voice_name),
                    voice_name,
                    seed_sites: &seed_sites,
                    seed_occurrence: &seed_occurrence,
                };
                let (pattern, _span) = eval_pattern_expr(body, &env)?;
                let next = CueBody::Pattern(pattern);
                cues.entry(name.clone())
                    .and_modify(|existing| *existing = existing.clone().merge(next.clone()))
                    .or_insert(next);
            }
            Stmt::VoiceDecl {
                name, bus, body, ..
            } => {
                let resolved = buses.get(bus);
                let source_bus = resolved.map_or(bus.as_str(), |route| route.source.as_str());
                let channel = resolved
                    .and_then(|route| route.channel)
                    .unwrap_or_else(|| channel_for_bus(source_bus));
                let steps = resolved.map_or(&[][..], |route| route.transforms.as_slice());
                // Top-level `Expr::Automate` voice body materialises
                // as an AutomationPlan; the voice still gets an
                // empty pattern entry so downstream tooling sees the
                // voice listed.
                if let Expr::Automate {
                    curve,
                    from,
                    to,
                    span,
                    unit,
                } = body
                {
                    let bar_t = Ticks::from(bars_per_voice.max(1)) * cycle.cycle_ticks();
                    let plan =
                        build_automation_plan(curve, from, to, span, unit, &bindings, ppq, bar_t)?;
                    automations.insert(name.clone(), plan);
                    voices.insert(name.clone(), Pattern::empty(""));
                    continue;
                }
                let bus_class = source_bus.to_ascii_lowercase();
                if channel != 9
                    && !bus_class.contains("drum")
                    && !bus_class.contains("perc")
                    && !contains_modal_degree(body, &selectors)
                {
                    pitched_voices.insert(name.clone());
                }
                let seed_occurrence = Cell::new(0);
                let mut seed_sites = stochastic_site_spans(body);
                for step in steps {
                    seed_sites.extend(stochastic_site_spans(step));
                }
                let env = PatternEnv {
                    bindings: &bindings,
                    selectors: selectors.clone(),
                    scan_steps: None,
                    registry,
                    transform_trace: &transform_trace,
                    pitch_bends: &pitch_bends,
                    pitch_gesture_evidence: &pitch_gesture_evidence,
                    distributions: &distributions,
                    markov_chains: &markov_chains,
                    sieves: &sieves,
                    transform_env: &transform_env,
                    long_transforms: &long_transforms,
                    solver_plans: &solver_plans,
                    key: &key,
                    scale: &scale,
                    root: &root,
                    tuning: tuning.as_deref(),
                    bpm,
                    bars: bars_per_voice.max(1),
                    ppq,
                    cycle: cycle.clone(),
                    channel,
                    voice_name: name.clone(),
                    seed_path: voice_seed_path(root_seed, name),
                    seed_sites: &seed_sites,
                    seed_occurrence: &seed_occurrence,
                };
                let (mut pattern, mut span) = eval_pattern_expr(body, &env)?;
                for step in steps {
                    (pattern, span) = apply_transform(&pattern, span, step, &env)?;
                }
                if let Expr::Solve {
                    slots,
                    hole,
                    constraints,
                    plan,
                    seed,
                    objective,
                    live: Some(live),
                } = body
                {
                    if !steps.is_empty() {
                        return Err(ScheduleError::BusProjection(BusProjectionError {
                            bus: bus.clone(),
                            detail: format!(
                                "pattern transforms cannot process live solver updates for voice '{name}'"
                            ),
                            span: stmt.span(),
                        }));
                    }
                    let descriptor = build_live_solver_descriptor(
                        LiveSolverRequest {
                            slots: *slots,
                            hole: *hole,
                            constraints,
                            plan,
                            seed: *seed,
                            horizon_bars: live.horizon_bars,
                            objective: objective.as_deref(),
                        },
                        &env,
                    )?;
                    live_solvers.insert(name.clone(), descriptor);
                }
                // A materializer may deliberately assign several structural
                // parts to distinct channels. Preserve that generic routing
                // evidence. Ordinary single-channel expressions still inherit
                // the declared bus channel, including let-bound patterns.
                let first_channel = pattern.events().first().map(MidiEvent::channel);
                let has_multiple_channels = first_channel.is_some_and(|first| {
                    pattern
                        .events()
                        .iter()
                        .any(|event| event.channel() != first)
                });
                let pattern = if has_multiple_channels {
                    pattern
                } else {
                    pattern.with_channel(channel)
                };
                voices.insert(name.clone(), pattern);
            }
            Stmt::ModDecl { name, source, .. } => {
                if let Some(plan) = build_modulation_plan(source).map_err(|detail| {
                    ScheduleError::InvalidModulation {
                        name: name.clone(),
                        detail,
                    }
                })? {
                    modulations.insert(name.clone(), plan);
                }
            }
            Stmt::TheoryDecl { axis, value, span } if axis == "rhythm" => {
                let name = expect_string(value).unwrap_or_else(|| render_expr(value));
                let (resolved, beat_unit) = neume_recipe::cycle_form_from_rhythm_recipe_at_ppq(
                    &name, ppq,
                )
                .map_err(|_| ScheduleError::UnknownRecipe {
                    axis: axis.clone(),
                    recipe: name,
                    span: Some(*span),
                })?;
                cycle = resolved;
                meter = Some((cycle.pulse_count(), beat_unit));
            }
            Stmt::SectionDecl {
                name,
                unit,
                range,
                voices: vs,
                strategy,
                scene,
                intensity,
                theory_override,
                click,
                ..
            } => {
                let intensity_value = match intensity.as_ref() {
                    Some(e) => eval_numeric_top(e, &bindings),
                    None => None,
                };
                let theory = theory_override.as_ref().map(|t| {
                    let recipe_name = match &t.value {
                        Expr::StringLit { value } => value.clone(),
                        Expr::Identifier { name, .. } | Expr::Symbol { name } => name.clone(),
                        Expr::QualifiedIdent { parts, .. } => parts.join("."),
                        _ => String::new(),
                    };
                    (t.axis.clone(), recipe_name)
                });
                sections.push(SectionPlan {
                    name: name.clone(),
                    unit: *unit,
                    range: *range,
                    voices: vs.clone(),
                    strategy: strategy.clone(),
                    scene: scene.clone(),
                    intensity: intensity_value,
                    theory_override: theory,
                    click: *click,
                });
            }
            _ => {}
        }
    }

    if !scale.is_empty() {
        let registry_name = match scale.as_str() {
            "major" => "ionian",
            "minor" => "aeolian",
            other => other,
        };
        let frame = neume_genres::modal_frame(registry_name)
            .or_else(|| neume_genres::modal_frame_for_recipe(registry_name))
            .expect("scale names are validated while scanning directives");
        for voice in &pitched_voices {
            if let Some(pattern) = voices.get_mut(voice) {
                *pattern = neume_pattern_transform::quantize::quantize(pattern, frame);
            }
        }
    }

    // `@swing r` applies as an implicit groove transform uniformly to every
    // voice: odd sixteenth-grid positions shift later by
    // `round(r * ppq/4)` ticks, where `r` is the fraction of a
    // sixteenth by which those positions move. The meter-derived bar
    // length resets the grid index at each bar so the groove tracks the
    // active meter.
    if let Some(ratio) = swing {
        let grid: Ticks = Ticks::from(ppq / 4);
        let swing_ticks = (ratio * grid as f64).round() as Ticks;
        let bar_ticks = cycle.cycle_ticks();
        for pattern in voices.values_mut() {
            *pattern = neume_pattern_transform::swing::swing(pattern, swing_ticks, grid, bar_ticks);
        }
    }

    let mut tempo = materialize_tempo(prog, bpm, cycle.cycle_ticks());

    let transform_applications = transform_trace.into_inner();
    let pitch_bends = pitch_bends.into_inner();
    let pitch_gesture_evidence = pitch_gesture_evidence.into_inner();
    let structural_transitions =
        schedule_structural_transitions(&mut voices, &cycle, &mut tempo, &transform_applications)?;

    let schedule = Schedule {
        bpm,
        ppq,
        voices,
        buses,
        materializations: scheduled_materializations,
        pitch_bends,
        pitch_gesture_evidence,
        sections,
        key,
        scale,
        tuning,
        meter,
        cycle,
        swing,
        tempo,
        root,
        cues,
        midi_cc_maps: materializations.midi_cc_maps.clone(),
        midi_cc_transitions: materializations.midi_cc_transitions.clone(),
        performance_macros: materializations.performance_macros.clone(),
        live_solvers,
        cue_triggers,
        automations,
        modulations,
        structural_transitions,
        title,
        composer,
        album,
    };
    Ok(TracedSchedule {
        schedule,
        trace: RenderTrace {
            transform_applications,
            schema_colimits,
        },
    })
}

fn schedule_structural_transitions(
    voices: &mut BTreeMap<String, Pattern<MidiEvent>>,
    cycle: &CycleForm,
    tempo: &mut Vec<TempoPoint>,
    applications: &[TransformApplicationTrace],
) -> Result<Vec<neume_pattern_transform::StructuralTransitionEvidence>, ScheduleError> {
    let mut requests = BTreeMap::<String, BTreeMap<String, String>>::new();
    for application in applications
        .iter()
        .filter(|application| application.transform == "transition")
    {
        let profile = application
            .args
            .first()
            .and_then(|argument| transition_symbol(argument))
            .ok_or_else(|| ScheduleError::StructuralTransition {
                profile: "<invalid>".into(),
                detail: "first argument must be a profile symbol".into(),
            })?;
        let role = application
            .args
            .get(1)
            .and_then(|argument| transition_symbol(argument))
            .ok_or_else(|| ScheduleError::StructuralTransition {
                profile: profile.clone(),
                detail: "second argument must be a logical-role symbol".into(),
            })?;
        let bindings = requests.entry(profile.clone()).or_default();
        if let Some(first) = bindings.insert(role.clone(), application.voice.clone()) {
            return Err(ScheduleError::StructuralTransition {
                profile,
                detail: format!(
                    "logical role `{role}` is bound more than once: `{first}` and `{}`",
                    application.voice
                ),
            });
        }
    }
    let mut profiles = requests
        .into_iter()
        .map(|(identity, bindings)| {
            neume_genres::structural_transition_profile(&identity)
                .map(|transition| (transition, bindings))
                .ok_or_else(|| ScheduleError::StructuralTransition {
                    profile: identity,
                    detail: "profile is not registered".into(),
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    profiles.sort_by_key(|(transition, _)| transition.start_cycle);

    let mut previous_end = None;
    let mut evidence = Vec::with_capacity(profiles.len());
    for (transition, bindings) in profiles {
        let start_tick = transition.start_tick(cycle);
        let end_tick = transition.end_tick(cycle);
        if previous_end.is_some_and(|previous| start_tick < previous) {
            return Err(ScheduleError::StructuralTransition {
                profile: transition.identity,
                detail: "transition overlaps a preceding structural transition".into(),
            });
        }
        if tempo.iter().any(|point| {
            (start_tick <= point.at_tick && point.at_tick <= end_tick) && point.at_tick != 0
        }) {
            return Err(ScheduleError::StructuralTransition {
                profile: transition.identity,
                detail: "transition overlaps an explicit tempo control point".into(),
            });
        }
        let active_bpm = tempo
            .iter()
            .rev()
            .find(|point| point.at_tick <= start_tick)
            .map_or(120.0, |point| point.bpm);
        let target_bpm = active_bpm * transition.tempo.target.factor();
        tempo.push(TempoPoint {
            at_tick: start_tick,
            bpm: active_bpm,
            ramp: Some(TempoRamp {
                target_tick: end_tick,
                target_bpm,
                curve: transition_curve_name(transition.tempo.curve).into(),
            }),
        });
        tempo.push(TempoPoint {
            at_tick: end_tick,
            bpm: target_bpm,
            ramp: None,
        });
        tempo.sort_by_key(|point| point.at_tick);
        let applied = neume_pattern_transform::apply_structural_transition(
            voices,
            cycle,
            &transition,
            bindings,
        )
        .map_err(|error| ScheduleError::StructuralTransition {
            profile: transition.identity,
            detail: error.to_string(),
        })?;
        previous_end = Some(end_tick);
        evidence.push(applied);
    }
    Ok(evidence)
}

fn transition_symbol(value: &str) -> Option<String> {
    let value = value
        .trim()
        .trim_matches(['\'', '"'])
        .strip_prefix(':')
        .unwrap_or(value);
    (!value.is_empty()
        && !value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control()))
    .then(|| value.to_owned())
}

const fn transition_curve_name(curve: neume_core::Ease) -> &'static str {
    match curve {
        neume_core::Ease::Hold => "hold",
        neume_core::Ease::Linear => "linear",
        neume_core::Ease::EaseIn => "ease-in",
        neume_core::Ease::EaseOut => "ease-out",
        neume_core::Ease::EaseInOut => "ease-in-out",
    }
}

/// Materialise every `@tempo` / `tempo at bar ...` statement into a
/// chronological [`TempoPoint`] timeline. Seeds `(0, bpm, None)` so a
/// program that only ramps still has a defined starting BPM, then for
/// each [`Stmt::TempoEvent`] pushes a `Set` point or a ramp start plus
/// a post-ramp tail point. Bar positions convert to ticks through the
/// meter-aware [`meter_bar_ticks`] so a non-4/4 program places its
/// tempo seams on the real bar grid.
fn materialize_tempo(prog: &Program, bpm: f64, bar_ticks: Ticks) -> Vec<TempoPoint> {
    let mut points: Vec<TempoPoint> = vec![TempoPoint {
        at_tick: 0,
        bpm,
        ramp: None,
    }];
    for stmt in &prog.statements {
        if let Stmt::TempoEvent { at_bar, kind, .. } = stmt {
            let tick = (*at_bar * bar_ticks as f64).round() as Ticks;
            match kind {
                TempoKind::Set { bpm } => {
                    push_or_replace_tempo(&mut points, tick, *bpm, None);
                }
                TempoKind::Ramp {
                    from_bpm,
                    target_bpm,
                    over_bars,
                    curve,
                } => {
                    let target_tick = tick + (*over_bars * bar_ticks as f64).round() as Ticks;
                    let ramp = TempoRamp {
                        target_tick,
                        target_bpm: *target_bpm,
                        curve: TempoCurve::as_token(*curve).to_owned(),
                    };
                    // Inherit the start BPM from the most recent point
                    // (or its ramp target when the prior point was
                    // mid-ramp) unless the source pinned it explicitly.
                    let start_bpm = from_bpm.unwrap_or_else(|| {
                        points
                            .last()
                            .map_or(bpm, |p| p.ramp.as_ref().map_or(p.bpm, |r| r.target_bpm))
                    });
                    push_or_replace_tempo(&mut points, tick, start_bpm, Some(ramp));
                    // Emit a tail point at `target_tick` so the timeline
                    // carries the post-ramp steady state as an explicit
                    // anchor.
                    push_or_replace_tempo(&mut points, target_tick, *target_bpm, None);
                }
            }
        }
    }
    points
}

/// Push a [`TempoPoint`] or, when one already anchors `tick`, update its
/// BPM (and ramp, when a new one is supplied). Mirrors the live
/// tempo-map builder so both timelines agree point-for-point.
fn push_or_replace_tempo(
    points: &mut Vec<TempoPoint>,
    tick: Ticks,
    bpm: f64,
    ramp: Option<TempoRamp>,
) {
    if let Some(idx) = points.iter().position(|p| p.at_tick == tick) {
        points[idx].bpm = bpm;
        if ramp.is_some() {
            points[idx].ramp = ramp;
        }
        return;
    }
    points.push(TempoPoint {
        at_tick: tick,
        bpm,
        ramp,
    });
}

/// Rewrite a pattern's pitches using a long-form transform's rules.
///
/// A rule with both sides as integer pitches (e.g. `60 |-> 67`) maps
/// every event whose pitch matches the lhs to a new event with the
/// rhs pitch. Rules whose lhs is an identifier (a "scale degree"
/// name) without a runtime mapping table are no-ops at the value
/// level - they were already validated structurally by the
/// `transform_checks` checker.
fn apply_long_transform_rules(
    pattern: &Pattern<MidiEvent>,
    rules: &[(Expr, Expr)],
) -> Pattern<MidiEvent> {
    let mut map: std::collections::HashMap<u8, u8> = std::collections::HashMap::new();
    for (lhs, rhs) in rules {
        let lhs_pitch = match lhs {
            Expr::PitchAtom { midi, .. } => Some((*midi).clamp(0, 127) as u8),
            Expr::Number { value, .. } if value.fract() == 0.0 => {
                Some((*value as i64).clamp(0, 127) as u8)
            }
            _ => None,
        };
        let rhs_pitch = match rhs {
            Expr::PitchAtom { midi, .. } => Some((*midi).clamp(0, 127) as u8),
            Expr::Number { value, .. } if value.fract() == 0.0 => {
                Some((*value as i64).clamp(0, 127) as u8)
            }
            _ => None,
        };
        if let (Some(l), Some(r)) = (lhs_pitch, rhs_pitch) {
            map.insert(l, r);
        }
    }
    if map.is_empty() {
        return pattern.clone();
    }
    pattern.map(|ev| {
        if let Some(new_p) = map.get(&ev.pitch()) {
            ev.with_pitch(*new_p)
        } else {
            ev
        }
    })
}

#[allow(clippy::too_many_arguments, clippy::unnecessary_wraps)]
fn build_automation_plan(
    curve: &str,
    from: &Expr,
    to: &Expr,
    span: &Expr,
    unit: &str,
    bindings: &BTreeMap<String, (Pattern<MidiEvent>, Ticks)>,
    ppq: u32,
    bar_ticks: Ticks,
) -> Result<AutomationPlan, ScheduleError> {
    let from_v = eval_numeric_top(from, bindings).unwrap_or(0.0);
    let to_v = eval_numeric_top(to, bindings).unwrap_or(127.0);
    let span_v = eval_numeric_top(span, bindings).unwrap_or(1.0);
    #[allow(clippy::match_same_arms)]
    let span_ticks = match unit.to_ascii_lowercase().as_str() {
        "bars" | "bar" => Ticks::from((span_v.max(0.0) as u32).max(1)) * bar_ticks,
        "beats" | "beat" => Ticks::from((span_v.max(0.0) as u32).max(1)) * Ticks::from(ppq),
        "ms" => Ticks::from(((span_v / 1000.0) * f64::from(ppq) * 2.0).max(1.0) as u32),
        "ticks" | "tick" => Ticks::from((span_v.max(1.0) as u32).max(1)),
        _ => Ticks::from((span_v.max(0.0) as u32).max(1)) * bar_ticks,
    };
    // Sample at one point per 1/16th note for fluid curves, capped to
    // 256 samples so very long automations stay reasonable.
    let resolution = Ticks::from(ppq / 4).max(Ticks::from(1u32));
    let mut samples = (span_ticks / resolution) as usize;
    samples = samples.clamp(2, 256);
    let mut points = Vec::with_capacity(samples);
    for i in 0..samples {
        let t = i as f64 / (samples - 1).max(1) as f64;
        let v = curve_interp(curve, from_v, to_v, t);
        let cc = (v.clamp(0.0, 127.0)).round() as u8;
        let offset = (Ticks::from(i as u32) * span_ticks) / Ticks::from(samples as u32);
        points.push((offset, cc));
    }
    Ok(AutomationPlan {
        curve: curve.to_string(),
        from: from_v,
        to: to_v,
        span_ticks,
        points,
        cc: 1,
    })
}

#[allow(clippy::match_same_arms)]
fn curve_interp(curve: &str, from: f64, to: f64, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let curved = match curve {
        ":linear" | "linear" => t,
        ":exp" | "exp" => t.powf(2.5),
        ":log" | "log" => 1.0 - (1.0 - t).powf(2.5),
        ":cos" | "cos" => 0.5 - 0.5 * (std::f64::consts::PI * t).cos(),
        ":sine" | "sine" => (std::f64::consts::FRAC_PI_2 * t).sin(),
        _ => t,
    };
    from + (to - from) * curved
}

fn build_modulation_plan(source: &crate::ast::ModSource) -> Result<Option<ModulationPlan>, String> {
    use crate::ast::ModSource;
    let ModSource::Lfo { kwargs } = source else {
        return Ok(None);
    };
    let mut freq = 1.0_f64;
    let mut shape = String::from("sine");
    let mut depth = 1.0_f64;
    let mut cc = 1_u8;
    let mut channel = 0_u8;
    for kw in kwargs {
        match kw.key.as_str() {
            "freq" | "hz" => {
                if let Some(v) = eval_numeric_const(&kw.value) {
                    freq = v;
                }
            }
            "shape" => match &kw.value {
                Expr::Identifier { name, .. } | Expr::Symbol { name } => {
                    shape.clone_from(name);
                }
                Expr::StringLit { value } => shape.clone_from(value),
                _ => {}
            },
            "depth" => {
                if let Some(v) = eval_numeric_const(&kw.value) {
                    depth = v.clamp(0.0, 1.0);
                }
            }
            "cc" => {
                if let Some(v) = eval_numeric_const(&kw.value) {
                    cc = v.clamp(0.0, 127.0) as u8;
                }
            }
            "channel" | "ch" => {
                if let Some(v) = eval_numeric_const(&kw.value) {
                    channel = v.clamp(0.0, 15.0) as u8;
                }
            }
            _ => {}
        }
    }
    if !freq.is_finite() || freq <= 0.0 {
        return Err(format!(
            "LFO frequency must be positive and finite, got {freq}"
        ));
    }
    let signal = match shape.as_str() {
        "sine" => SignalSpec::Sine {
            period: SIGNAL_CYCLE_TICKS,
            phase: 0.0,
        },
        "saw" => SignalSpec::Saw {
            period: SIGNAL_CYCLE_TICKS,
        },
        "triangle" | "tri" => SignalSpec::Tri {
            period: SIGNAL_CYCLE_TICKS,
        },
        "square" | "sq" => SignalSpec::Square {
            period: SIGNAL_CYCLE_TICKS,
            duty: 0.5,
        },
        "random" | "rand" => SignalSpec::RandHold {
            seed: 0,
            step: SIGNAL_CYCLE_TICKS,
        },
        other => {
            return Err(format!(
                "unknown LFO shape `{other}`; expected sine, saw, triangle, square, or random"
            ));
        }
    };
    Ok(Some(ModulationPlan {
        freq_hz: freq,
        shape,
        signal,
        depth,
        cc,
        channel,
    }))
}

fn expect_string(e: &Expr) -> Option<String> {
    match e {
        Expr::StringLit { value } => Some(value.clone()),
        Expr::Identifier { name, .. } | Expr::Symbol { name } => Some(name.clone()),
        _ => None,
    }
}

fn expect_f64(e: &Expr) -> Option<f64> {
    match e {
        Expr::Number { value, .. } => Some(*value),
        Expr::Unary { op, operand } if op == "-" => {
            if let Expr::Number { value, .. } = operand.as_ref() {
                Some(-*value)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn expect_u64(e: &Expr) -> Option<u64> {
    let Expr::Number {
        value, is_float, ..
    } = e
    else {
        return None;
    };
    let valid = !*is_float
        && value.is_finite()
        && *value >= 0.0
        && value.fract() == 0.0
        && *value < u64::MAX as f64;
    valid.then_some(*value as u64)
}

fn voice_seed_path(root: u64, voice_name: &str) -> SeedPath {
    SeedPath::root(root).child(SeedLabel::Name(voice_name.to_owned()))
}

fn stochastic_site_spans(expr: &Expr) -> Vec<u32> {
    fn visit(expr: &Expr, spans: &mut Vec<u32>) {
        match expr {
            Expr::Call { span, .. } | Expr::WeightedChoice { span, .. } if !span.is_empty() => {
                spans.push(span.start);
            }
            _ => {}
        }
        for child in crate::transform_checks::expr_children(expr) {
            visit(child, spans);
        }
    }

    let mut spans = Vec::new();
    visit(expr, &mut spans);
    spans
}

fn expect_meter(e: &Expr) -> Option<(Vec<u32>, u32)> {
    match e {
        Expr::Fraction {
            numerator,
            denominator,
        } => {
            if *numerator <= 0 || *denominator <= 0 {
                return None;
            }
            Some((
                vec![u32::try_from(*numerator).ok()?],
                u32::try_from(*denominator).ok()?,
            ))
        }
        Expr::BinOp { op, left, right } if op == "/" => {
            let denominator = expect_positive_u32(right)?;
            let mut groups = Vec::new();
            collect_additive_meter_groups(left, &mut groups)?;
            (!groups.is_empty()).then_some((groups, denominator))
        }
        _ => None,
    }
}

fn collect_additive_meter_groups(expr: &Expr, groups: &mut Vec<u32>) -> Option<()> {
    match expr {
        Expr::BinOp { op, left, right } if op == "+" => {
            collect_additive_meter_groups(left, groups)?;
            collect_additive_meter_groups(right, groups)
        }
        other => {
            groups.push(expect_positive_u32(other)?);
            Some(())
        }
    }
}

/// Top-level numeric evaluation for directive / section arguments.
/// Handles literal numbers, signed unary, and the four arithmetic
/// binops. Returns `None` for anything richer than constant folding.
fn eval_numeric_top(
    e: &Expr,
    bindings: &BTreeMap<String, (Pattern<MidiEvent>, Ticks)>,
) -> Option<f64> {
    let _ = bindings; // Numeric bindings are not consulted here.
    eval_numeric_const(e)
}

fn eval_numeric_const(e: &Expr) -> Option<f64> {
    match e {
        Expr::Number { value, .. } => Some(*value),
        Expr::Fraction {
            numerator,
            denominator,
        } if *denominator != 0 => Some(*numerator as f64 / *denominator as f64),
        Expr::Unary { op, operand } => {
            let v = eval_numeric_const(operand)?;
            match op.as_str() {
                "-" => Some(-v),
                "+" => Some(v),
                _ => None,
            }
        }
        Expr::BinOp { op, left, right } => {
            let l = eval_numeric_const(left)?;
            let r = eval_numeric_const(right)?;
            match op.as_str() {
                "+" => Some(l + r),
                "-" => Some(l - r),
                "*" => Some(l * r),
                "/" if r != 0.0 => Some(l / r),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Drum-name fallback for a bus that declares no explicit `ch`
/// attribute. Channel-9 (zero-indexed) is the General MIDI percussion
/// channel, so buses named `drums`, `perc`, or `percussion` route
/// there; every other undeclared bus defaults to channel 0. Buses
/// carrying `@ ch=N` bypass this fallback.
fn channel_for_bus(bus: &str) -> u8 {
    match bus {
        "drums" | "perc" | "percussion" => 9,
        _ => 0,
    }
}

fn expect_positive_f64(e: &Expr) -> Option<f64> {
    match e {
        Expr::Number { value, .. } if *value > 0.0 => Some(*value),
        _ => None,
    }
}

fn expect_positive_u32(e: &Expr) -> Option<u32> {
    match e {
        Expr::Number { value, .. } if *value > 0.0 && value.fract() == 0.0 => {
            let truncated = value.trunc();
            if truncated <= f64::from(u32::MAX) {
                Some(truncated as u32)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn render_expr(e: &Expr) -> String {
    crate::unparse::unparse_expr(e)
}

fn expr_form_tag(e: &Expr) -> &'static str {
    match e {
        Expr::Hole { .. } => "hole",
        Expr::Lambda { .. } => "function value",
        Expr::Invoke { .. } => "function application",
        Expr::Variant { .. } => "variant",
        Expr::Destructure { .. } => "destructuring",
        Expr::WithInstance { .. } => "scoped effect instance",
        Expr::PitchAtom { .. } => "pitch",
        Expr::Number { .. } => "number",
        Expr::Fraction { .. } => "fraction",
        Expr::Symbol { .. } => "symbol",
        Expr::MiniString { .. } => "mini",
        Expr::Solve { .. } => "solve",
        Expr::SolveChain { .. } => "solve_chain",
        Expr::GisWalk { .. } => "gis_walk",
        Expr::StringLit { .. } => "string",
        Expr::Identifier { .. } => "ident",
        Expr::Pipe { .. } => "pipe",
        Expr::Compose { .. } => "compose",
        Expr::Stack { .. } => "stack",
        Expr::BinOp { .. } => "binop",
        Expr::Unary { .. } => "unary",
        Expr::Call { .. } => "call",
        Expr::FieldAccess { .. } => "field",
        Expr::Index { .. } => "index",
        Expr::ListExpr { .. } => "list",
        Expr::TupleExpr { .. } => "tuple",
        Expr::QualifiedIdent { .. } => "qualified",
        Expr::If { .. } => "if",
        Expr::Let { .. } => "let_in",
        Expr::Match { .. } => "match",
        Expr::Do { .. } => "do",
        Expr::Quote { .. } => "quote",
        Expr::At { .. } => "at",
        Expr::Perform { .. } => "perform",
        Expr::Branch { .. } => "branch",
        Expr::Commit { .. } => "commit",
        Expr::Arc { .. } => "arc",
        Expr::Automate { .. } => "automate",
        Expr::LoopForever { .. } => "loop",
        Expr::Cycle { .. } => "cycle",
        Expr::WeightedChoice { .. } => "weighted_choice",
        Expr::Seed { .. } => "seed",
        Expr::RecordExpr { .. } => "record",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;
    use neume_pattern_transform::registry::{
        PatternTransform, PatternTransformArg, PatternTransformContext, PatternTransformError,
        PatternTransformRegistry,
    };
    use std::sync::Arc;

    struct ExtensionIdentity;

    impl PatternTransform for ExtensionIdentity {
        fn name(&self) -> &'static str {
            "extension_identity"
        }

        fn apply(
            &self,
            pattern: &Pattern<MidiEvent>,
            _args: &[PatternTransformArg],
            ctx: &PatternTransformContext,
        ) -> Result<(Pattern<MidiEvent>, Ticks), PatternTransformError> {
            Ok((pattern.clone(), ctx.span))
        }
    }

    #[test]
    fn mini_voice_schedules() {
        let prog = parse("@bpm 120\nvoice kick on drums = \"bd ~ bd ~\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert!((sched.bpm - 120.0).abs() < f64::EPSILON);
        assert_eq!(sched.ppq, DEFAULT_PPQ);
        let kick = sched.voices.get("kick").expect("kick scheduled");
        assert!(!kick.events().is_empty(), "kick has events");
    }

    #[test]
    fn caller_registry_transforms_flow_through_the_scheduler() {
        let prog = parse("voice lead on synth = \"60 62\" |> extension_identity\n").expect("parse");
        assert!(matches!(
            schedule(&prog),
            Err(ScheduleError::UnknownTransform { .. })
        ));

        let mut registry = neume_pattern_transform::default_registry();
        registry
            .insert(Arc::new(ExtensionIdentity))
            .expect("extension_identity is a valid transform name");
        let sched =
            schedule_with_registry(&prog, &registry).expect("extension transform schedules");
        assert_eq!(sched.voices["lead"].events().len(), 2);

        let mut empty = PatternTransformRegistry::new();
        empty
            .insert(Arc::new(ExtensionIdentity))
            .expect("extension_identity is a valid transform name");
        let sched = schedule_with_registry(&prog, &empty).expect("custom-only registry schedules");
        assert_eq!(sched.voices["lead"].events().len(), 2);
    }

    #[test]
    fn traced_schedule_records_canonical_transform_order_and_seed() {
        let prog = parse(concat!(
            "voice lead on synth = \"60 62\"",
            " |> transpose(12)",
            " |> humanize(10, 5, seed=7)\n",
        ))
        .expect("parse");
        let traced = schedule_traced(&prog).expect("schedule");
        assert_eq!(
            traced
                .trace
                .transform_applications
                .iter()
                .map(|application| application.transform.as_str())
                .collect::<Vec<_>>(),
            ["transpose", "humanize"]
        );
        assert_eq!(traced.trace.transform_applications[0].args, ["12"]);
        assert_eq!(
            traced.trace.transform_applications[1].args,
            ["10", "5", "seed=7"]
        );
        assert_eq!(traced.trace.transform_applications[1].seed, Some(7));
    }

    #[test]
    fn traced_schedule_records_checked_module_schema_colimits() {
        let module = |name: &str, extends: &[&str]| Stmt::ModuleDecl {
            span: Span::default(),
            name: name.to_owned(),
            params: Vec::new(),
            signature: None,
            extends: extends.iter().map(|parent| (*parent).to_owned()).collect(),
            exports: Vec::new(),
            body: Vec::new(),
        };
        let prog = Program {
            statements: vec![
                module("parent_a", &[]),
                module("parent_b", &[]),
                module("child", &["parent_a", "parent_b"]),
            ],
        };
        let traced = schedule_traced(&prog).expect("schedule");

        assert_eq!(traced.trace.schema_colimits.len(), 1);
        assert_eq!(
            traced.trace.schema_colimits[0].inputs,
            ["parent_a", "parent_b"]
        );
        assert_eq!(traced.trace.schema_colimits[0].policy, None);
    }

    #[test]
    fn ppq_directive_overrides_default() {
        let prog = parse("@ppq 960\nvoice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.ppq, 960);
    }

    #[test]
    fn tempo_timeline_seeds_and_materialises_ramp_points() {
        // A single `@tempo ... from X to Y over N bars` lifts to a ramp
        // anchored at bar 0. At 480 PPQ / 4-4 a bar is 1920 ticks, so a
        // 4-bar ramp targets tick 7680.
        let prog = parse(
            "@bpm 88\n@tempo curve 'ease-in-out' from 88 to 96 over 4 bars\nvoice k on drums = \"bd\"\n",
        )
        .unwrap();
        let sched = schedule(&prog).unwrap();
        // Seed at tick 0 carrying the ramp, plus a tail anchor at the
        // ramp target.
        assert_eq!(sched.tempo.len(), 2, "seed + tail: {:?}", sched.tempo);
        let seed = &sched.tempo[0];
        assert_eq!(seed.at_tick, 0);
        assert!((seed.bpm - 88.0).abs() < f64::EPSILON);
        let ramp = seed.ramp.as_ref().expect("seed carries the ramp");
        assert_eq!(ramp.target_tick, 7680);
        assert!((ramp.target_bpm - 96.0).abs() < f64::EPSILON);
        assert_eq!(ramp.curve, "ease-in-out");
        let tail = &sched.tempo[1];
        assert_eq!(tail.at_tick, 7680);
        assert!((tail.bpm - 96.0).abs() < f64::EPSILON);
        assert!(tail.ramp.is_none());
    }

    #[test]
    fn tempo_set_points_land_on_meter_aware_bar_ticks() {
        // Under 6/8 a bar is EIGHTH * 6 = 1440 ticks at 480 PPQ, so a
        // `tempo at bar 2 = 90` set point lands at tick 2880, not the
        // 4/4 value of 3840.
        let prog = parse("@meter 6/8\ntempo at bar 2 = 90\nvoice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.tempo.len(), 2, "seed + set: {:?}", sched.tempo);
        assert_eq!(sched.tempo[0].at_tick, 0);
        assert_eq!(sched.tempo[1].at_tick, 2880);
        assert!((sched.tempo[1].bpm - 90.0).abs() < f64::EPSILON);
    }

    #[test]
    fn program_without_tempo_events_carries_only_the_seed() {
        let prog = parse("@bpm 100\nvoice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.tempo.len(), 1);
        assert_eq!(sched.tempo[0].at_tick, 0);
        assert!((sched.tempo[0].bpm - 100.0).abs() < f64::EPSILON);
        assert!(sched.tempo[0].ramp.is_none());
    }

    #[test]
    fn meter_bar_ticks_honours_numerator_and_denominator() {
        use neume_core::ticks::{BAR, EIGHTH};
        // Default 4/4 stays at one 4/4 bar.
        assert_eq!(meter_bar_ticks(schedule_meter(None), DEFAULT_PPQ), BAR);
        // 6/8 is six eighth-notes, not four quarters.
        assert_eq!(
            meter_bar_ticks(schedule_meter(Some((6, 8))), DEFAULT_PPQ),
            EIGHTH * 6
        );
        // 3/4 is three quarters.
        assert_eq!(
            meter_bar_ticks(schedule_meter(Some((3, 4))), DEFAULT_PPQ),
            neume_core::ticks::QUARTER * 3
        );
        // A `@ppq` override scales the bar length linearly.
        assert_eq!(
            meter_bar_ticks(schedule_meter(Some((6, 8))), 960),
            2 * EIGHTH * 6
        );
    }

    #[test]
    fn six_eight_note_layout_and_bar_span_agree() {
        use neume_core::ticks::EIGHTH;
        // A single mini token fills the whole bar. Under 6/8 that bar
        // is six eighths, and the note-layout span (the event's
        // duration) must equal the EOT-padding span (meter_bar_ticks),
        // so both derivations agree on one source of truth.
        let prog = parse("@meter 6/8\nvoice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.meter, Some((6, 8)));
        let k = sched.voices.get("k").expect("voice k scheduled");
        let ev = k.events().first().expect("one event");
        let bar = meter_bar_ticks(schedule_meter(sched.meter), sched.ppq);
        assert_eq!(bar, EIGHTH * 6);
        assert_eq!(ev.duration_ticks(), bar);
    }

    #[test]
    fn additive_meter_builds_grouped_seven_eight_cycle() {
        use neume_core::ticks::EIGHTH;

        let prog = parse("@meter 2+2+3/8\nvoice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.meter, Some((7, 8)));
        assert_eq!(sched.cycle.groups(), &[2, 2, 3]);
        assert_eq!(sched.cycle.cycle_ticks(), 7 * EIGHTH);
        let event = sched.voices["k"].events().first().unwrap();
        assert_eq!(event.duration_ticks(), 7 * EIGHTH);
    }

    #[test]
    fn cycle_directive_realises_adi_recipe() {
        use neume_core::ticks::QUARTER;

        let prog = parse("@cycle carnatic_adi\nvoice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.cycle.groups(), &[4, 2, 2]);
        assert_eq!(sched.cycle.cycle_ticks(), 8 * QUARTER);
        assert_eq!(
            sched.voices["k"].events().first().unwrap().duration_ticks(),
            8 * QUARTER
        );
    }

    #[test]
    fn kopanitsa_cycle_uses_eighth_note_pulses() {
        let prog = parse("@cycle kopanitsa\nvoice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.meter, Some((11, 8)));
        assert_eq!(sched.cycle.groups(), &[2, 2, 3, 2, 2]);
        assert_eq!(sched.cycle.cycle_ticks(), 2_640);
    }

    #[test]
    fn rhythm_theory_realises_teental_khali_cycle() {
        let prog =
            parse("theory rhythm : hindustani_teental\nvoice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.cycle.groups(), &[4, 4, 4, 4]);
        assert_eq!(sched.cycle.group_labels()[2], StrokeClass::Khali);
    }

    #[test]
    fn four_on_floor_recipe_is_one_bar_of_sixteenth_pulses() {
        use neume_core::ticks::{BAR, QUARTER};

        let prog = parse(concat!(
            "@bpm 122\n",
            "@bars 128\n",
            "@meter 4/4\n",
            "theory rhythm : four_on_floor\n",
            "voice kick on drums = \"36 36 36 36\"\n",
        ))
        .unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.cycle.cycle_ticks(), BAR);
        assert_eq!(sched.meter, Some((16, 16)));
        assert_eq!(
            sched.voices["kick"]
                .events()
                .iter()
                .map(MidiEvent::start_tick)
                .collect::<Vec<_>>(),
            vec![0, QUARTER, 2 * QUARTER, 3 * QUARTER]
        );
    }

    #[test]
    fn bars_directive_does_not_stretch_atomic_mini_notation() {
        use neume_core::ticks::{BAR, QUARTER};

        let prog = parse("@bars 8\nvoice v on synth = \"60 62 64 65\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        let events = sched.voices["v"].events();
        assert_eq!(
            events.iter().map(MidiEvent::start_tick).collect::<Vec<_>>(),
            vec![0, QUARTER, 2 * QUARTER, 3 * QUARTER]
        );
        assert!(
            events
                .iter()
                .all(|event| event.start_tick() + event.duration_ticks() <= BAR)
        );
    }

    #[test]
    fn son_clave_recipe_is_one_four_four_bar() {
        use neume_core::ticks::{BAR, SIXTEENTH};

        let prog = parse("@cycle :son_clave_3_2\nvoice grid on drums = \"36*16\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.cycle.cycle_ticks(), BAR);
        assert_eq!(sched.meter, Some((16, 16)));
        let events = sched.voices["grid"].events();
        assert_eq!(events.len(), 16);
        for (index, event) in events.iter().enumerate() {
            assert_eq!(event.start_tick(), index as i64 * SIXTEENTH);
        }
    }

    #[test]
    fn strip_transform_uses_grouped_cycle_length() {
        use neume_core::ticks::EIGHTH;

        let prog = parse(concat!(
            "@meter 2+2+3/8\n",
            "@bars 3\n",
            "voice v on default = pattern [\n",
            "  \"60\"\n",
            "  \"61\"\n",
            "  \"62\"\n",
            "] |> strip(1, 2)\n",
        ))
        .unwrap();
        let sched = schedule(&prog).unwrap();
        let bar = 7 * EIGHTH;
        let starts: Vec<Ticks> = sched.voices["v"]
            .events()
            .iter()
            .map(MidiEvent::start_tick)
            .collect();
        assert_eq!(starts, vec![0, 2 * bar]);
    }

    #[test]
    fn section_plan_is_recorded_in_source_order() {
        let src = "voice k on drums = \"bd\"\nvoice s on drums = \"sd\"\n\
                   section 'A' bars 0..16 voices [k]\n\
                   section 'B' cycles 16..32 voices [s] strategy basic\n";
        let prog = parse(src).unwrap();
        let sched = schedule(&prog).unwrap();
        assert_eq!(sched.sections.len(), 2);
        assert_eq!(sched.sections[0].name, "A");
        assert_eq!(sched.sections[0].unit, SectionUnit::Bars);
        assert_eq!(sched.sections[1].unit, SectionUnit::Cycles);
        assert_eq!(sched.sections[1].strategy, "basic");
    }

    #[test]
    fn pipe_voice_body_with_unknown_transform_reports_unknown_transform() {
        let prog = parse("voice k on drums = \"bd\" |> nonexistent_transform\n").unwrap();
        let err = schedule(&prog).unwrap_err();
        match err {
            ScheduleError::UnknownTransform { name, .. } => {
                assert_eq!(name, "nonexistent_transform");
            }
            other => panic!("expected UnknownTransform, got {other:?}"),
        }
    }

    #[test]
    fn voice_body_pipe_transpose_applies() {
        let prog = parse("voice v on drums = \"60 62 64 65\" |> transpose(7)\n").unwrap();
        let sched = schedule(&prog).unwrap();
        let pat = sched.voices.get("v").unwrap();
        let pitches: Vec<u8> = pat.events().iter().map(MidiEvent::pitch).collect();
        assert_eq!(pitches, vec![67, 69, 71, 72]);
    }

    #[test]
    fn voice_body_compose_concatenates_in_time() {
        let prog = parse(concat!(
            "@bars 1\n",
            "voice v on drums = \"60 62 64 65\" >> \"67 69 71 72\"\n",
        ))
        .unwrap();
        let sched = schedule(&prog).unwrap();
        let pat = sched.voices.get("v").unwrap();
        let events = pat.events();
        // 8 notes total, second half starts at bar 1 (1920 ticks at PPQ 480).
        assert_eq!(events.len(), 8);
        assert_eq!(events[0].start_tick(), 0);
        assert_eq!(events[4].start_tick(), 1920);
    }

    #[test]
    fn let_binding_referenced_by_voice() {
        let prog = parse(concat!(
            "let subj = \"60 62 64 65\"\n",
            "voice s on keys = subj\n",
        ))
        .unwrap();
        let sched = schedule(&prog).unwrap();
        let pat = sched.voices.get("s").unwrap();
        assert_eq!(pat.events().len(), 4);
    }

    #[test]
    fn rest_function_takes_space_in_concat() {
        let prog = parse(concat!(
            "@bars 1\n",
            "voice v on drums = rest(2) >> \"60 62 64 65\"\n",
        ))
        .unwrap();
        let sched = schedule(&prog).unwrap();
        let pat = sched.voices.get("v").unwrap();
        // First event starts at bar 2 (2 bars of rest = 3840 ticks).
        assert_eq!(pat.events()[0].start_tick(), 3840);
    }

    #[test]
    fn directives_populate_schedule_fields() {
        let prog = parse(concat!(
            "@bpm 92\n",
            "@ppq 480\n",
            "@bars 4\n",
            "@key 'C minor'\n",
            "@scale 'dorian'\n",
            "@tuning '24edo'\n",
            "@meter 7/8\n",
            "@swing 0.18\n",
            "@root 'A2'\n",
        ))
        .unwrap();
        let s = schedule(&prog).unwrap();
        assert!((s.bpm - 92.0).abs() < 1e-9);
        assert_eq!(s.ppq, 480);
        assert_eq!(s.key, "C minor");
        assert_eq!(s.scale, "dorian");
        assert_eq!(s.tuning.as_deref(), Some("24edo"));
        assert_eq!(s.meter, Some((7, 8)));
        assert!(s.swing.is_some_and(|x| (x - 0.18).abs() < 1e-9));
        assert_eq!(s.root, "A2");
    }

    #[test]
    fn scale_directive_implicitly_quantizes_pitched_voices() {
        let rendered =
            schedule(&parse("@scale 'yaman'\n@root 'C4'\nvoice alap on synth = \"45\"\n").unwrap())
                .unwrap();
        let event = rendered.voices["alap"].events()[0];
        let frame = neume_genres::modal_frame("yaman").unwrap();
        assert_ne!(event.pitch(), 45);
        assert!(
            frame
                .ascent
                .iter()
                .chain(&frame.descent)
                .any(|degree| *degree == u32::from(event.pitch()) % frame.degree_count())
        );

        let drums =
            schedule(&parse("@scale 'yaman'\n@root 'C4'\nvoice kit on drums = \"45\"\n").unwrap())
                .unwrap();
        assert_eq!(drums.voices["kit"].events()[0].pitch(), 45);
    }

    #[test]
    fn modal_degree_materialization_requires_an_explicit_pitch_origin() {
        let error = schedule(&parse("@scale 'yaman'\nvoice alap on synth = \"^1 ^3\"\n").unwrap())
            .unwrap_err();
        assert!(error.to_string().contains("requires `@root`, `@key`"));
    }

    #[test]
    fn mode_walk_requires_an_explicit_pitch_origin() {
        let error =
            schedule(&parse("voice alap on synth = mode_walk(:yaman, steps=4, step=1)\n").unwrap())
                .unwrap_err();
        assert!(matches!(
            error,
            ScheduleError::BadArg {
                ref func,
                ref got,
                ..
            } if func == "mode_walk" && got == "no pitch origin"
        ));
    }

    #[test]
    fn unknown_tuning_is_a_schedule_error() {
        let prog = parse("@tuning 'not-a-tuning'\n").unwrap();
        assert!(matches!(
            schedule(&prog),
            Err(ScheduleError::UnknownTuning { name, .. }) if name == "not-a-tuning"
        ));
    }

    #[test]
    fn live_solve_descriptor_and_steer_cue_are_typed() {
        let source = concat!(
            "voice alto on synth = solve { slots 4 of '?'; where [all_different]; plan lex; seed 7 } live horizon 1 bar\n",
            "on cue 'darker': steer alto post(max_pitch(64))\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        let descriptor = rendered.live_solvers.get("alto").unwrap();
        assert_eq!(descriptor.commit_horizon(), rendered.cycle.cycle_ticks());
        let CueBody::Solver(command) = &rendered.cues["darker"] else {
            panic!("expected solver cue");
        };
        assert_eq!(command.voice(), "alto");
        assert_eq!(command.edits().len(), 4);
        let (_handle, horizon) = descriptor.spawn().unwrap();
        assert_eq!(horizon, rendered.cycle.cycle_ticks());
    }

    #[test]
    fn gis_pitch_walk_is_seeded_and_recipe_backed() {
        let source = concat!(
            "@seed 23\n",
            "voice bass on synth = walk bass over :twelve_tet from 48 step { -2:1, 0:2, +2:1 } bounds 36..60 reflect every 1/8\n",
        );
        let first = schedule(&parse(source).unwrap()).unwrap();
        let second = schedule(&parse(source).unwrap()).unwrap();
        assert_eq!(first.voices["bass"], second.voices["bass"]);
        assert_eq!(first.voices["bass"].events().len(), 8);
        assert_eq!(first.voices["bass"].events()[0].pitch(), 48);
        assert!(
            first.voices["bass"]
                .events()
                .iter()
                .all(|event| (36..=60).contains(&event.pitch()))
        );
        assert_eq!(
            first.voices["bass"]
                .events()
                .iter()
                .map(MidiEvent::pitch)
                .collect::<Vec<_>>(),
            [48, 46, 46, 46, 46, 48, 46, 46]
        );
    }

    #[test]
    fn free_abelian_walk_rejects_scalar_reflect_bounds() {
        let source = "voice lattice on synth = walk lattice over :ji_5_limit from [0, 0, 0] step { [0, -1, 1]:1, [0, 1, -1]:1 } bounds -3..3 reflect every 1/8\n";
        assert!(matches!(
            schedule(&parse(source).unwrap()),
            Err(ScheduleError::GisWalk { walk, detail })
                if walk == "lattice"
                    && detail.contains("coordinate-valued free-abelian walks cannot use scalar bounds")
        ));
    }

    #[test]
    fn free_abelian_ji_walk_schedules_a_seeded_coordinate_trajectory() {
        let source = concat!(
            "@seed 23\n@bars 4\n",
            "voice lattice on synth = walk lattice over :ji_5_limit from [0, 0, 0] step { [0, 0, 0]:2, [0, 1, -1]:1, [0, -1, 1]:1 } every 1/4\n",
        );
        let first = schedule(&parse(source).unwrap()).unwrap();
        let second = schedule(&parse(source).unwrap()).unwrap();
        assert_eq!(first.voices["lattice"], second.voices["lattice"]);
        assert_eq!(first.voices["lattice"].events().len(), 16);
        assert_eq!(first.voices["lattice"].events()[0].pitch(), 60);
    }

    #[test]
    fn gis_walk_reports_scalar_coordinate_mismatches() {
        let scalar_ji =
            "voice v on synth = walk v over :ji_5_limit from 0 step { 1:1 } every 1/4\n";
        assert!(matches!(
            schedule(&parse(scalar_ji).unwrap()),
            Err(ScheduleError::GisWalk { detail, .. })
                if detail.contains("requires a 3-coordinate list start")
        ));
        let list_edo = "voice v on synth = walk v over :twelve_tet from [0, 0, 0] step { [1, 0, 0]:1 } every 1/4\n";
        assert!(matches!(
            schedule(&parse(list_edo).unwrap()),
            Err(ScheduleError::GisWalk { detail, .. })
                if detail.contains("requires a scalar start")
        ));
    }

    #[test]
    fn at_swing_applies_swing_transform() {
        // Sixteen sixteenth-notes across one bar. `@swing 0.12` shifts
        // the odd sixteenth-grid positions later by
        // `round(0.12 * ppq/4)` ticks and leaves the even positions in
        // place, in every voice.
        let prog = parse(concat!(
            "@bars 1\n",
            "@swing 0.12\n",
            "voice v on drums = \"60 60 60 60 60 60 60 60 60 60 60 60 60 60 60 60\"\n",
        ))
        .unwrap();
        let s = schedule(&prog).unwrap();
        let grid = i64::from(s.ppq / 4);
        let swing_ticks = (0.12 * grid as f64).round() as i64;
        assert!(swing_ticks > 0, "swing shift must be observable");
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 16);
        for (i, e) in pat.events().iter().enumerate() {
            let base = i as i64 * grid;
            let expected = base + if i % 2 == 1 { swing_ticks } else { 0 };
            assert_eq!(e.start_tick(), expected, "event {i}");
        }
        // A concrete odd position moved; the adjacent even one did not.
        assert_eq!(pat.events()[1].start_tick(), grid + swing_ticks);
        assert_eq!(pat.events()[2].start_tick(), grid * 2);
    }

    #[test]
    fn no_swing_directive_leaves_grid_unshifted() {
        let prog = parse(concat!(
            "@bars 1\n",
            "voice v on drums = \"60 60 60 60 60 60 60 60 60 60 60 60 60 60 60 60\"\n",
        ))
        .unwrap();
        let s = schedule(&prog).unwrap();
        let grid = i64::from(s.ppq / 4);
        let pat = s.voices.get("v").unwrap();
        for (i, e) in pat.events().iter().enumerate() {
            assert_eq!(e.start_tick(), i as i64 * grid, "event {i}");
        }
    }

    #[test]
    fn arithmetic_in_transform_args_constant_folds() {
        let prog = parse("voice v on drums = \"60 62 64 65\" |> transpose(5 + 2)\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        let pitches: Vec<u8> = pat.events().iter().map(MidiEvent::pitch).collect();
        assert_eq!(pitches, vec![67, 69, 71, 72]);
    }

    #[test]
    fn weighted_choice_picks_a_pattern_deterministically() {
        // The choice is seeded from the voice name so re-running the
        // same source program produces the same pattern. We can't
        // assert which arm is picked without committing to a seed
        // implementation, but we can assert the result is non-empty
        // and matches one of the alternatives.
        let prog =
            parse("voice v on drums = weighted_choice [(1, \"60 62\"), (1, \"64 65\")]\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        let pitches: Vec<u8> = pat.events().iter().map(MidiEvent::pitch).collect();
        assert!(pitches == vec![60, 62] || pitches == vec![64, 65]);
    }

    #[test]
    fn random_picks_one_alternative_deterministically() {
        let prog = parse("voice v on drums = random([\"60 62\", \"64 65\", \"67 69\"])\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        let pitches: Vec<u8> = pat.events().iter().map(MidiEvent::pitch).collect();
        assert!(
            pitches == vec![60, 62] || pitches == vec![64, 65] || pitches == vec![67, 69],
            "got {pitches:?}"
        );
        // Re-parse and re-schedule: same program → same pattern.
        let s2 = schedule(
            &parse("voice v on drums = random([\"60 62\", \"64 65\", \"67 69\"])\n").unwrap(),
        )
        .unwrap();
        let p2: Vec<u8> = s2
            .voices
            .get("v")
            .unwrap()
            .events()
            .iter()
            .map(MidiEvent::pitch)
            .collect();
        assert_eq!(pitches, p2);
    }

    #[test]
    fn probability_zero_yields_empty_pattern() {
        let prog = parse("voice v on drums = probability(0.0, \"60 62 64 65\")\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert!(pat.events().is_empty(), "p=0 should drop the pattern");
    }

    #[test]
    fn probability_one_yields_full_pattern() {
        let prog = parse("voice v on drums = probability(1.0, \"60 62 64 65\")\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 4);
    }

    #[test]
    fn declared_solver_plan_drives_solve_expression() {
        let source = concat!(
            "solver s = strategy(var: metric_weight_first, val: weighted_random, explore: dfs(backjump: true), seed: 42)\n",
            "voice lead on synth = solve { slots 4 of '?'; where [all_different]; plan s; seed 7 }\n",
        );
        let first = schedule(&parse(source).unwrap()).unwrap();
        let second = schedule(&parse(source).unwrap()).unwrap();
        assert_eq!(first.voices["lead"], second.voices["lead"]);
        assert_eq!(first.voices["lead"].events().len(), 4);
    }

    #[test]
    fn solve_chain_refines_a_skeleton_into_a_surface_pattern() {
        let source = concat!(
            "voice lead on synth = solve chain { ",
            "level skeleton: slots 1 of '?' where [], plan lex; ",
            "level surface: elaborate each 1..2 where [neighbor_within(2)], plan lex; }\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        let events = rendered.voices["lead"].events();
        assert_eq!(events.len(), 2, "the non-minimum arity branch is selected");
        assert!(
            events
                .windows(2)
                .all(|pair| pair[0].start_tick() <= pair[1].start_tick())
        );
        assert_eq!(events.first().map(MidiEvent::start_tick), Some(0));
        assert!(events.last().is_some_and(|event| event.start_tick() < 1920));
    }

    #[test]
    fn minimize_clause_selects_the_objective_optimizer() {
        let source = concat!(
            "voice alto on synth = solve { slots 3 of '?'; ",
            "where [all_different]; plan lex; seed 0; ",
            "minimize dist(contour(alto), target [1, 0, 0]) weight 1.0; ",
            "optimize with branch_bound }\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        let pitches = rendered.voices["alto"]
            .events()
            .iter()
            .map(MidiEvent::pitch)
            .collect::<Vec<_>>();
        assert_eq!(pitches.len(), 3);
        assert!(pitches.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn interaction_objective_materializes_both_named_voices() {
        let source = concat!(
            "voice duo on synth = solve { slots 2 of '?'; where []; plan lex; seed 0; ",
            "minimize dist(interaction(alto, tenor), recipe 'hocket') weight 1.0; ",
            "optimize with branch_bound }\n",
        );
        let first = schedule(&parse(source).unwrap()).unwrap();
        let second = schedule(&parse(source).unwrap()).unwrap();
        assert_eq!(first.voices["duo"], second.voices["duo"]);
        assert_eq!(first.voices["duo"].events().len(), 4);
        assert_eq!(
            first.voices["duo"]
                .events()
                .iter()
                .map(MidiEvent::start_tick)
                .collect::<Vec<_>>(),
            [0, 0, 960, 960]
        );
    }

    #[test]
    fn ornament_preserves_its_pitch_bend_stream_in_the_schedule() {
        let source = concat!(
            "@tuning 'sruti_22'\n",
            "voice alap on synth = \"60 64\" |> ornament(:kampita, depth=1, rate=5)\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        assert!(!rendered.voices["alap"].events().is_empty());
        let bends = &rendered.pitch_bends["alap"];
        assert!(!bends.events().is_empty());
        assert!(bends.events().windows(2).all(|pair| {
            neume_core::Event::start_tick(&pair[0]) <= neume_core::Event::start_tick(&pair[1])
        }));
        assert!(bends.events().iter().all(|bend| bend.channel() == 0));
        let evidence = &rendered.pitch_gesture_evidence["alap"];
        assert_eq!(evidence.len(), 2);
        assert!(evidence.iter().all(|item| {
            item.target_kind() == neume_core::PitchGestureTargetKind::BuiltInSynth
                && !item.clipped()
        }));
    }

    #[test]
    fn modulation_plan_samples_the_closed_signal_algebra() {
        let rendered =
            schedule(&parse("mod wob = lfo freq=1.0 shape=saw depth=1.0\n").unwrap()).unwrap();
        let plan = &rendered.modulations["wob"];
        assert!(matches!(&plan.signal, SignalSpec::Saw { .. }));
        assert_eq!(plan.sample_cc(0.0), 0);
        assert_eq!(plan.sample_cc(0.25), 32);
        assert_eq!(plan.sample_cc(0.5), 64);
    }

    #[test]
    fn unknown_modulation_shape_is_rejected() {
        let program = parse("mod wob = lfo freq=1.0 shape=hexagon\n").unwrap();
        assert!(matches!(
            schedule(&program),
            Err(ScheduleError::InvalidModulation { name, detail })
                if name == "wob" && detail.contains("hexagon")
        ));
    }

    #[test]
    fn named_punctuation_expands_through_the_generic_transform_contract() {
        let rendered =
            schedule(&parse("voice tabla on drums = \"\" |> punctuate(:theka_teental)\n").unwrap())
                .unwrap();
        let events = rendered.voices["tabla"].events();
        assert_eq!(events.len(), 16);
        for (phase, expected_pitch) in [(8, 38), (9, 42), (10, 42), (11, 39)] {
            let event = events
                .iter()
                .find(|event| event.start_tick() == phase * 120)
                .unwrap();
            assert_eq!(
                event.pitch(),
                expected_pitch,
                "khali phase {phase} must preserve the named bol"
            );
        }
        assert!(events.iter().any(|event| event.pitch() == 35));
    }

    #[test]
    fn named_role_extraction_produces_complementary_voice_parts() {
        let source = concat!(
            "let figure = \"60 62 64 65 67 69 71 72\"\n",
            "voice polos on synth = figure |> role(:kotekan_polos_sangsih, :polos)\n",
            "voice sangsih on synth = figure |> role(:kotekan_polos_sangsih, :sangsih)\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        let polos = rendered.voices["polos"]
            .events()
            .iter()
            .map(MidiEvent::start_tick)
            .collect::<std::collections::BTreeSet<_>>();
        let sangsih = rendered.voices["sangsih"]
            .events()
            .iter()
            .map(MidiEvent::start_tick)
            .collect::<std::collections::BTreeSet<_>>();
        assert!(polos.is_disjoint(&sangsih));
        assert_eq!(polos.len(), 4);
        assert_eq!(sangsih.len(), 4);
        assert_eq!(
            polos.union(&sangsih).copied().collect::<Vec<_>>(),
            [0, 240, 480, 720, 960, 1200, 1440, 1680]
        );
    }

    #[test]
    fn named_groove_compiles_into_existing_transforms() {
        let source = "voice pocket on drums = \"60 62 64 65 67 69 71 72 71 69 67 65 64 62 60 59\" |> groove(:dilla_swing)\n";
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        let starts = rendered.voices["pocket"]
            .events()
            .iter()
            .map(MidiEvent::start_tick)
            .collect::<Vec<_>>();
        assert_ne!(starts, (0..16).map(|index| index * 120).collect::<Vec<_>>());
        assert_eq!(starts[1], 139);
        assert_eq!(starts[2], 240);
        assert_eq!(rendered, schedule(&parse(source).unwrap()).unwrap());
    }

    #[test]
    fn one_transition_coordinates_tempo_density_roles_punctuation_and_leadership() {
        let source = concat!(
            "@bpm 120\n",
            "let boundary_pattern = pattern [\n    \"36\"\n    \"36\"\n    \"36\"\n    \"36\"\n    \"36\"\n    \"36\"\n    \"36\"\n    \"36\"\n]\n",
            "let upper_pattern = pattern [\n    \"60\"\n    \"61\"\n    \"62\"\n    \"63\"\n    \"64\"\n    \"65\"\n    \"66\"\n    \"67\"\n]\n",
            "let direction_pattern = pattern [\n    \"67\"\n    \"66\"\n    \"65\"\n    \"64\"\n    \"63\"\n    \"62\"\n    \"61\"\n    \"60\"\n]\n",
            "let drum_pattern = pattern [\n    \"38\"\n    \"38\"\n    \"38\"\n    \"38\"\n    \"38\"\n    \"38\"\n    \"38\"\n    \"38\"\n]\n",
            "voice boundary on drums = boundary_pattern ",
            "|> transition(:returning_light_expansion, :boundary)\n",
            "voice upper on synth = upper_pattern ",
            "|> transition(:returning_light_expansion, :elaboration)\n",
            "voice direction on synth = direction_pattern ",
            "|> transition(:returning_light_expansion, :melodic_direction)\n",
            "voice drum on drums = drum_pattern ",
            "|> transition(:returning_light_expansion, :leader)\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        assert!((rendered.bpm - 120.0).abs() < f64::EPSILON);
        assert_eq!(rendered.structural_transitions.len(), 1);
        let evidence = &rendered.structural_transitions[0];
        assert_eq!(
            evidence.transition,
            "central_javanese.returning_light.expansion.v1"
        );
        assert_eq!(evidence.roles.len(), 2);
        assert!(rendered.voices["upper"].len() > 8);
        assert_eq!(
            rendered.voices["direction"].events()[0].start_tick(),
            evidence.start_tick
        );
        assert!(
            rendered.voices["boundary"]
                .events()
                .iter()
                .filter(|event| event.start_tick() >= evidence.end_tick)
                .all(|event| event.velocity() == 120)
        );
        let ramp = rendered
            .tempo
            .iter()
            .find(|point| point.at_tick == evidence.start_tick)
            .and_then(|point| point.ramp.as_ref())
            .unwrap();
        assert_eq!(ramp.target_tick, evidence.end_tick);
        assert!((ramp.target_bpm - 90.0).abs() < f64::EPSILON);
        assert_eq!(
            evidence.provenance.corpus_id,
            "sumarsam_temporal_density.returning_light_teaching.v1"
        );
    }

    #[test]
    fn incomplete_transition_bindings_are_rejected() {
        let source = "let drum_pattern = pattern [\n    \"38\"\n    \"38\"\n    \"38\"\n    \"38\"\n    \"38\"\n    \"38\"\n]\nvoice drum on drums = drum_pattern |> transition(:returning_light_expansion, :leader)\n";
        assert!(matches!(
            schedule(&parse(source).unwrap()),
            Err(ScheduleError::StructuralTransition { profile, detail })
                if profile == "central_javanese.returning_light.expansion.v1"
                    && detail.contains("no composition binding")
        ));
    }

    #[test]
    fn obsolete_irama_scalar_is_not_a_registered_transform() {
        let source = "voice balungan on synth = \"60 62\" |> irama(2)\n";
        assert!(matches!(
            schedule(&parse(source).unwrap()),
            Err(ScheduleError::UnknownTransform { name, .. }) if name == "irama"
        ));
    }

    #[test]
    fn series_infers_edo_from_the_active_tuning() {
        let inferred = schedule(
            &parse("@tuning '24edo'\nvoice row on synth = \"48 53 49\" |> series(:t, 1)\n")
                .unwrap(),
        )
        .unwrap();
        let explicit = schedule(
            &parse("@tuning '24edo'\nvoice row on synth = \"48 53 49\" |> series(:t, 1, 24)\n")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(inferred.voices["row"], explicit.voices["row"]);
    }

    #[test]
    fn phase_process_reuses_delay_and_preserves_cycle_hierarchy() {
        let source = "voice phase on synth = \"60\" |> process(:phase, 3, 15)\n";
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        assert_eq!(
            rendered.voices["phase"]
                .events()
                .iter()
                .map(MidiEvent::start_tick)
                .collect::<Vec<_>>(),
            vec![0, 1935, 3870]
        );

        let observations = (0..2)
            .map(|cycle| neume_pattern_transform::CycleObservation {
                cycle,
                offset: i64::from(cycle) * 120,
                pattern: Pattern::from_events(
                    [MidiEvent::new(i64::from(cycle) * 120, 60, 60, 100, 0).unwrap()],
                    "cycle",
                ),
                span: 120,
            })
            .collect::<Vec<_>>();
        let trace = neume_pattern_transform::ProcessTrace {
            observations,
            total_span: 240,
        };
        let hierarchy = process_trace_hierarchy(&trace);
        assert_eq!(
            neume_hierarchy::events(&hierarchy),
            trace
                .observations
                .iter()
                .flat_map(|observation| observation.pattern.events().iter().copied())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn rewrite_process_lowers_nested_rule_and_symbol_data() {
        let source = concat!(
            "voice lsys on synth = \"60\" |> process(",
            ":rewrite, [(:A, [:A, :B]), (:B, [:A])], [:A], ",
            "[(:A, [60]), (:B, [67])], 3)\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        let events = rendered.voices["lsys"].events();
        assert_eq!(events.len(), 6);
        assert_eq!(
            events.iter().map(MidiEvent::pitch).collect::<Vec<_>>(),
            [60, 60, 67, 60, 67, 60]
        );
        assert_eq!(
            events.iter().map(MidiEvent::start_tick).collect::<Vec<_>>(),
            [0, 1920, 2560, 3840, 4480, 5120]
        );
    }

    #[test]
    fn estimated_markov_unfold_is_reproducible_and_prefix_stable() {
        let source = concat!(
            "@seed 23\n",
            "@bars 2\n",
            "voice bass on synth = \"60 62 64 62 60 67 64 62\"\n",
            "markov mel order 2 over :pitch from voice bass\n",
            "voice lead on synth = unfold mel from [60, 62] for 32 steps\n",
        );
        let first = schedule(&parse(source).unwrap()).unwrap();
        let second = schedule(&parse(source).unwrap()).unwrap();
        assert_eq!(first.voices["lead"], second.voices["lead"]);
        assert_eq!(first.voices["lead"].events().len(), 32);

        let longer =
            schedule(&parse(&source.replace("for 32 steps", "for 64 steps")).unwrap()).unwrap();
        let first_pitches = first.voices["lead"]
            .events()
            .iter()
            .map(MidiEvent::pitch)
            .collect::<Vec<_>>();
        let longer_prefix = longer.voices["lead"]
            .events()
            .iter()
            .take(32)
            .map(MidiEvent::pitch)
            .collect::<Vec<_>>();
        assert_eq!(first_pitches, longer_prefix);
    }

    #[test]
    fn inline_markov_stream_accepts_drum_symbols() {
        let source = concat!(
            "@seed 4\n",
            "markov drums order 1 { \"k\": { \"k\": 1, \"s\": 3 }, \"s\": { \"k\": 3, \"h\": 1 } }\n",
            "voice generated on drums = stream drums from [\"k\"]\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        let pitches = rendered.voices["generated"]
            .events()
            .iter()
            .map(MidiEvent::pitch)
            .collect::<Vec<_>>();
        assert_eq!(pitches.len(), 16);
        assert!(pitches.iter().all(|pitch| [36, 38, 42].contains(pitch)));
    }

    #[test]
    fn sieve_rhythm_realizes_union_on_sixteenth_grid() {
        let source = concat!(
            "let s = sieve (3@0 | 4@1)\n",
            "voice drums on kit = rhythm s on 1/16\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        let starts = rendered.voices["drums"]
            .events()
            .iter()
            .map(MidiEvent::start_tick)
            .collect::<Vec<_>>();
        assert_eq!(starts, [0, 120, 360, 600, 720, 1080, 1440, 1560, 1800]);
    }

    #[test]
    fn sieve_conditions_exact_distributions() {
        let source = concat!(
            "let odds = sieve 2@1\n",
            "let raw = dist { 60: 1, 61: 1, 62: 1, 63: 1 }\n",
            "let selected = condition raw by odds\n",
            "voice lead on synth = draw selected\n",
        );
        let rendered = schedule(&parse(source).unwrap()).unwrap();
        assert!([61, 63].contains(&rendered.voices["lead"].events()[0].pitch()));
    }

    #[test]
    fn grace_transform_runs_through_neume_pattern_transform() {
        let prog =
            parse("voice v on drums = \"60 62 64 65\" |> grace(1.0, 1, 30, 20, :above, 42)\n")
                .unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        // probability 1.0 should add a grace note before each event.
        assert!(pat.events().len() >= 8, "got {} events", pat.events().len());
    }

    #[test]
    fn phrase_transform_runs_through_neume_pattern_transform() {
        let prog =
            parse("voice v on drums = \"60 62 64 65\" |> phrase(:breathe, 1, 0.5)\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 4);
    }

    #[test]
    fn noise_transform_runs_through_neume_pattern_transform() {
        let prog = parse("voice v on drums = \"60 62 64 65\" |> noise(:velocity, 8, 7)\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 4);
    }

    #[test]
    fn push_pull_transform_runs_through_neume_pattern_transform() {
        let prog =
            parse("voice v on drums = \"60 62 64 65\" |> push_pull([(0, 10), (2, -5)])\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 4);
    }

    #[test]
    fn velocity_arc_transform_runs_through_neume_pattern_transform() {
        let prog =
            parse("voice v on drums = \"60 62 64 65\" |> velocity_arc(0, 1, 0, 0.3)\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 4);
    }

    #[test]
    fn long_form_transform_rewrites_pitches_by_numeric_rule() {
        let src = concat!(
            "transform drop_oct : raga -> diatonic where\n",
            "    72 \u{21A6} 60\n",
            "voice v on drums = \"72 72 72 72\" |> drop_oct\n",
        );
        let prog = parse(src).unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        // Every event's pitch is rewritten from 72 to 60.
        assert!(pat.events().iter().all(|ev| ev.pitch() == 60));
    }

    #[test]
    fn humanize_transform_runs_through_neume_pattern_transform() {
        let prog = parse("voice v on drums = \"60 62 64 65\" |> humanize(10, 5)\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 4);
    }

    #[test]
    fn repeated_user_transform_calls_get_distinct_stochastic_paths() {
        fn starts(pipe: &str) -> Vec<Ticks> {
            let source = format!(
                "@seed 17\ntransform wobble = __in__ |> humanize(20, 0)\nvoice v on drums = \"60 61 62 63\"{pipe}\n"
            );
            schedule(&parse(&source).unwrap())
                .unwrap()
                .voices
                .remove("v")
                .unwrap()
                .events()
                .iter()
                .map(MidiEvent::start_tick)
                .collect()
        }

        let untouched = starts("");
        let once = starts(" |> wobble");
        let twice = starts(" |> wobble |> wobble");
        assert!(untouched.iter().zip(&once).any(|(base, one)| base != one));
        assert!(
            untouched
                .iter()
                .zip(&once)
                .zip(&twice)
                .skip(1)
                .any(|((base, one), two)| two - base != 2 * (one - base)),
            "the second user-transform invocation reused the first invocation's random stream"
        );
    }

    #[test]
    fn explicit_seed_rebases_user_transform_and_compose_subtrees() {
        fn render(root: u64, pipe: &str) -> Vec<(Ticks, u8)> {
            let source = format!(
                "@seed {root}\ntransform wobble = __in__ |> humanize(20, 8)\nvoice v on synth = \"60 61 62 63\"{pipe}\n"
            );
            schedule(&parse(&source).unwrap())
                .unwrap()
                .voices
                .remove("v")
                .unwrap()
                .events()
                .iter()
                .map(|event| (event.start_tick(), event.velocity()))
                .collect()
        }

        assert_eq!(
            render(1, " |> wobble(seed=23)"),
            render(999, " |> wobble(seed=23)")
        );
        assert_eq!(
            render(
                1,
                " |> compose(humanize(20, 8), noise(:velocity, 5), seed=23)"
            ),
            render(
                999,
                " |> compose(humanize(20, 8), noise(:velocity, 5), seed=23)"
            )
        );
    }

    #[test]
    fn weighted_choice_sites_are_not_forced_to_the_same_branch() {
        let mut found_independent_draw = false;
        for seed in 0..128 {
            let source = format!(
                "@seed {seed}\nvoice v on synth = weighted_choice [(1, \"60\"), (1, \"61\")] >> weighted_choice [(1, \"60\"), (1, \"61\")]\n"
            );
            let pattern = schedule(&parse(&source).unwrap())
                .unwrap()
                .voices
                .remove("v")
                .unwrap();
            let pitches: Vec<_> = pattern.events().iter().map(MidiEvent::pitch).collect();
            assert_eq!(pitches.len(), 2);
            if pitches[0] != pitches[1] {
                found_independent_draw = true;
                break;
            }
        }
        assert!(
            found_independent_draw,
            "distinct weighted_choice occurrences stayed perfectly correlated"
        );
    }

    #[test]
    fn root_seed_reproduces_and_changes_stochastic_voice() {
        fn render(seed: u64) -> Pattern<MidiEvent> {
            let source = format!(
                "@seed {seed}\nvoice v on synth = random([\"60\", \"61\", \"62\", \"63\"])\n"
            );
            schedule(&parse(&source).unwrap())
                .unwrap()
                .voices
                .remove("v")
                .unwrap()
        }

        assert_eq!(render(7).events(), render(7).events());
        let baseline = render(7);
        assert!(
            (8..64).any(|seed| render(seed).events() != baseline.events()),
            "changing the piece root never changed the stochastic voice"
        );
    }

    #[test]
    fn explicit_draw_label_is_stable_when_an_earlier_site_is_inserted() {
        let alone = parse(
            "@seed 9\nvoice v on synth = weighted_choice :fills [(1, \"60\"), (1, \"67\")]\n",
        )
        .unwrap();
        let preceded = parse(
            "@seed 9\nvoice v on synth = random([\"48\", \"49\"]) >> weighted_choice :fills [(1, \"60\"), (1, \"67\")]\n",
        )
        .unwrap();
        let alone_pitch = schedule(&alone).unwrap().voices["v"].events()[0].pitch();
        let preceded_pitch = schedule(&preceded).unwrap().voices["v"].events()[1].pitch();
        assert_eq!(alone_pitch, preceded_pitch);
    }

    #[test]
    fn seed_block_rebases_nested_stochastic_draws() {
        let source = concat!(
            "@seed 3\n",
            "voice v on synth = seed :take2 do\n",
            "    yield random([\"60\", \"67\"])\n",
        );
        let first = schedule(&parse(source).unwrap()).unwrap();
        let second = schedule(&parse(source).unwrap()).unwrap();
        assert_eq!(first.voices["v"].events(), second.voices["v"].events());
    }

    #[test]
    fn transform_seed_kwarg_preserves_positional_seed_stream() {
        let positional =
            parse("voice v on synth = \"60 62 64 65\" |> humanize(10, 5, 7)\n").unwrap();
        let keyword =
            parse("voice v on synth = \"60 62 64 65\" |> humanize(10, 5, seed=7)\n").unwrap();
        let positional = schedule(&positional).unwrap();
        let keyword = schedule(&keyword).unwrap();
        assert_eq!(
            positional.voices["v"].events(),
            keyword.voices["v"].events()
        );
    }

    #[test]
    fn unseeded_stochastic_transform_is_path_deterministic() {
        let source = "@seed 11\nvoice v on synth = \"60 62 64 65\" |> noise(:velocity, 8)\n";
        let first = schedule(&parse(source).unwrap()).unwrap();
        let second = schedule(&parse(source).unwrap()).unwrap();
        assert_eq!(first.voices["v"].events(), second.voices["v"].events());
    }

    #[test]
    fn color_transform_substitutes_pitches_through_dsl() {
        // `color([64, 67, 71], 1.0, 7)` replaces every pitch with one
        // of [64, 67, 71]. The seed argument fixes determinism.
        let prog =
            parse("voice v on drums = \"60 62 64 65\" |> color([64, 67, 71], 1.0, 7)\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 4);
        for ev in pat.events() {
            assert!(
                matches!(ev.pitch(), 64 | 67 | 71),
                "pitch {} not in substitution set",
                ev.pitch()
            );
        }
    }

    #[test]
    fn density_transform_emits_pattern_through_dsl() {
        // `density([60], 8, 1.0, 100, 0)` emits 8 quarter-bar kicks.
        // The input pattern is ignored (density is a generator).
        let prog = parse("voice v on drums = \"~\" |> density([60], 8, 1.0, 100, 0)\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        assert_eq!(pat.events().len(), 8);
        for ev in pat.events() {
            assert_eq!(ev.pitch(), 60);
        }
    }

    #[test]
    fn color_with_zero_chance_preserves_pattern() {
        // Identity law on `color`: chance = 0.0 is the identity.
        let prog = parse("voice v on drums = \"60 62 64 65\" |> color([99], 0.0, 0)\n").unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        let pitches: Vec<u8> = pat.events().iter().map(MidiEvent::pitch).collect();
        assert_eq!(pitches, vec![60, 62, 64, 65]);
    }

    #[test]
    fn user_defined_transform_short_form_aliases_a_chain() {
        let prog = parse(concat!(
            "transform up_a_fifth = __in__ |> transpose(7)\n",
            "voice v on drums = \"60 62 64 65\" |> up_a_fifth\n",
        ))
        .unwrap();
        let s = schedule(&prog).unwrap();
        let pat = s.voices.get("v").unwrap();
        let pitches: Vec<u8> = pat.events().iter().map(MidiEvent::pitch).collect();
        assert_eq!(pitches, vec![67, 69, 71, 72]);
    }

    #[test]
    fn section_intensity_lands_on_section_plan() {
        let prog = parse(concat!(
            "voice kick on drums = \"bd ~ bd ~\"\n",
            "section 'A' bars 0..16 voices [kick] intensity 0.5\n",
        ))
        .unwrap();
        let s = schedule(&prog).unwrap();
        let sect = s.sections.first().unwrap();
        assert!(sect.intensity.is_some_and(|x| (x - 0.5).abs() < 1e-9));
    }

    #[test]
    fn negative_bpm_errors() {
        let prog = parse("@bpm -10\nvoice k on drums = \"bd\"\n").unwrap();
        let err = schedule(&prog).unwrap_err();
        match err {
            ScheduleError::BadBpm { .. } => {}
            other => panic!("expected BadBpm, got {other:?}"),
        }
    }

    #[test]
    fn drums_bus_uses_gm_percussion_channel() {
        let prog = parse("voice k on drums = \"bd\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        let kick = sched.voices.get("k").unwrap();
        for ev in kick.events() {
            assert_eq!(ev.channel(), 9);
        }
    }

    #[test]
    fn other_bus_uses_channel_zero() {
        let prog = parse("voice lead on synth = \"60 62 64\"\n").unwrap();
        let sched = schedule(&prog).unwrap();
        let pat = sched.voices.get("lead").unwrap();
        for ev in pat.events() {
            assert_eq!(ev.channel(), 0);
        }
    }

    #[test]
    fn ch_attr_channel_resolution() {
        // `bus pads @ ch=3` sets the zero-based channel to 2 for every
        // voice on that bus, and the scheduler honours it in export the
        // same way the live runtime honours it in playback.
        let prog = parse(concat!(
            "bus pads @ ch=3 : midi 'x'\n",
            "voice keys on pads = \"60 62 64\"\n",
        ))
        .unwrap();
        let sched = schedule(&prog).unwrap();
        let pat = sched.voices.get("keys").unwrap();
        assert!(!pat.events().is_empty(), "keys has events");
        for ev in pat.events() {
            assert_eq!(ev.channel(), 2, "ch=3 maps to zero-based channel 2");
        }
    }

    #[test]
    fn drums_without_ch_keeps_percussion_channel() {
        // A bus named `drums` with no explicit `ch` still falls back
        // to the General MIDI percussion channel 9.
        let prog = parse(concat!(
            "bus drums : midi 'x'\n",
            "voice kick on drums = \"bd ~\"\n",
        ))
        .unwrap();
        let sched = schedule(&prog).unwrap();
        let kick = sched.voices.get("kick").unwrap();
        assert!(!kick.events().is_empty(), "kick has events");
        for ev in kick.events() {
            assert_eq!(ev.channel(), 9);
        }
    }

    #[test]
    fn export_channel_matches_live_ch_attr() {
        // The scheduler's exported channel for a `@ ch=N` bus equals the
        // live runtime's `midi_channel` derivation (`N - 1`). This pins
        // the two paths to one channel so export and playback agree.
        for n in 1..=16u8 {
            let src = format!("bus pads @ ch={n} : midi 'x'\nvoice keys on pads = \"60\"\n");
            let prog = parse(&src).unwrap();
            let sched = schedule(&prog).unwrap();
            let pat = sched.voices.get("keys").unwrap();
            let expected = n - 1;
            for ev in pat.events() {
                assert_eq!(ev.channel(), expected, "ch={n} exports channel {expected}");
            }
        }
    }
}
