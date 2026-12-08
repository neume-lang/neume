//! Compile reusable typed MIDI macros into bounded transition tables.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use neume_package::PackageValue;
use serde::{Deserialize, Serialize};

use super::{
    CompileDiagnostic, Compiler, CoreExpr, CoreForm, DslType, EffectClass, Expr, Program, Span,
    Stmt, reduce,
};
use crate::ast::{PerformanceControl, PerformanceOutput, RouteFilter, RouteTarget};
use crate::runtime_providers::{matches_value, portable_type};

const PREFIX: &str = "$performance.";
const CC_VALUES: usize = 128;
/// Maximum simultaneous input gestures of a performance macro.
pub const MAX_PERFORMANCE_GESTURES: usize = 16;
const MAX_ROWS: usize = 65_536;
const MAX_SCORE_ROWS: usize = 4 * MAX_ROWS;

/// Maximum simultaneous output lanes of a performance macro.
pub const MAX_PERFORMANCE_LANES: usize = 16;

/// Prepared finite-step function shared by bindings of one performance macro.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerformanceMacroTable {
    /// Number of permitted states. State zero is the first authored value.
    pub state_count: usize,
    /// Output labels in the same order as the table columns.
    pub lanes: Vec<String>,
    /// One table per gesture. Each row contains the next state and lane values.
    pub gestures: BTreeMap<String, Vec<u8>>,
}

impl PerformanceMacroTable {
    /// Resolve one incoming gesture through the table.
    #[must_use]
    pub fn step(&self, gesture: &str, state: u8, value: u8) -> Option<(u8, &[u8])> {
        if usize::from(state) >= self.state_count || !value.is_ascii() {
            return None;
        }
        let width = 1 + self.lanes.len();
        let offset = (usize::from(state) * CC_VALUES + usize::from(value)) * width;
        let (next, outputs) = self
            .gestures
            .get(gesture)?
            .get(offset..offset + width)?
            .split_first()?;
        (usize::from(*next) < self.state_count && outputs.is_ascii()).then_some((*next, outputs))
    }

    /// Whether the table has a bounded shape and valid rows.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if !(1..=CC_VALUES).contains(&self.state_count)
            || !(1..=MAX_PERFORMANCE_LANES).contains(&self.lanes.len())
            || !(1..=MAX_PERFORMANCE_GESTURES).contains(&self.gestures.len())
            || self.lanes.windows(2).any(|pair| pair[0] >= pair[1])
            || self.state_count * CC_VALUES * self.gestures.len() > MAX_ROWS
        {
            return false;
        }
        let width = 1 + self.lanes.len();
        self.gestures.values().all(|table| {
            table.len() == self.state_count * CC_VALUES * width
                && table.is_ascii()
                && table
                    .chunks_exact(width)
                    .all(|row| usize::from(row[0]) < self.state_count)
        })
    }

    /// The largest prepared value in a lane, across every gesture and state.
    #[must_use]
    pub fn maximum(&self, lane: usize) -> Option<usize> {
        if lane >= self.lanes.len() {
            return None;
        }
        self.gestures
            .values()
            .flat_map(|values| {
                values
                    .chunks_exact(self.lanes.len() + 1)
                    .map(move |row| row[lane + 1])
            })
            .max()
            .map(usize::from)
    }
}

pub(crate) fn prepared_macros(
    program: &super::ExpandedProgram,
) -> BTreeMap<String, Arc<PerformanceMacroTable>> {
    program
        .definitions
        .iter()
        .filter_map(|(name, core)| {
            let name = name.strip_prefix(PREFIX)?;
            let CoreForm::PerformanceMacro(table) = &core.form else {
                return None;
            };
            Some((name.to_owned(), Arc::new(table.clone())))
        })
        .collect()
}

struct Signature {
    gestures: Vec<String>,
    lanes: Vec<String>,
    state: Option<DslType>,
}

impl Compiler<'_> {
    pub(super) fn compile_performance_macros(
        &mut self,
        program: &Program,
        definitions: &mut Vec<(String, CoreExpr)>,
        diagnostics: &mut Vec<CompileDiagnostic>,
    ) {
        let mut macros = BTreeMap::new();
        let mut budget = MAX_SCORE_ROWS;
        for statement in &program.statements {
            let Stmt::PerformanceMacroDecl {
                span,
                name,
                step,
                states,
            } = statement
            else {
                continue;
            };
            if macros.contains_key(name.as_str()) {
                diagnostics.push(error(
                    *span,
                    format!("performance macro `{name}` is declared twice"),
                ));
                continue;
            }
            match self.compile_performance_macro(name, step, states.as_ref(), *span, &mut budget) {
                Ok(table) => {
                    macros.insert(name.as_str(), (*span, table));
                }
                Err(diagnostic) => diagnostics.push(diagnostic),
            }
        }
        for statement in &program.statements {
            let Stmt::PerformanceRouteDecl {
                span,
                source,
                name,
                controls,
                outputs,
            } = statement
            else {
                continue;
            };
            let binding = match macros.get(name.as_str()) {
                Some((_, table)) => {
                    validate_binding(program, source, table, controls, outputs, *span)
                }
                None => Err(error(
                    *span,
                    format!("no prepared performance macro named `{name}`"),
                )),
            };
            if let Err(diagnostic) = binding {
                diagnostics.push(diagnostic);
            }
        }
        if diagnostics.is_empty() {
            definitions.extend(macros.into_iter().map(|(name, (span, table))| {
                let node = self.node(
                    span,
                    DslType::Unit,
                    BTreeSet::new(),
                    CoreForm::PerformanceMacro(table),
                    None,
                );
                (format!("{PREFIX}{name}"), node)
            }));
        }
    }

    fn compile_performance_macro(
        &mut self,
        name: &str,
        step: &str,
        domain: Option<&Expr>,
        span: Span,
        budget: &mut usize,
    ) -> Result<PerformanceMacroTable, CompileDiagnostic> {
        let signature = self
            .definitions
            .get(step)
            .ok_or_else(|| error(span, format!("unknown step function `{step}`")))
            .and_then(|core| signature(core, domain.is_some(), span))?;
        let states = if let Some((domain, state_type)) = domain.zip(signature.state.as_ref()) {
            let identities = self.identities.len();
            let compiled = self.compile_expr(domain, span);
            self.identities.truncate(identities);
            let compiled = compiled?;
            let Some(PackageValue::List(states)) = compiled.value else {
                return Err(error(
                    span,
                    "give a finite list of initial and permitted states",
                ));
            };
            if !compiled
                .effects
                .iter()
                .all(|effect| *effect == EffectClass::Pure)
                || !(1..=CC_VALUES).contains(&states.len())
                || !states.iter().enumerate().all(|(index, value)| {
                    matches_value(state_type, value) && !states[..index].contains(value)
                })
            {
                return Err(error(
                    span,
                    format!("give 1 to 128 distinct constant `{state_type}` states"),
                ));
            }
            states
        } else {
            vec![PackageValue::Unit]
        };

        let rows = states.len() * CC_VALUES * signature.gestures.len();
        if rows > MAX_ROWS || rows > *budget {
            return Err(error(
                span,
                "performance macro tables exceed the finite preparation budget",
            ));
        }
        *budget -= rows;
        reduce::prepare_performance_macro(
            name,
            &self.definitions[step],
            &signature.gestures,
            signature.lanes,
            &states,
            signature.state.is_some(),
            span,
            &self.definitions,
            self.providers,
        )
    }
}

fn signature(core: &CoreExpr, stateful: bool, span: Span) -> Result<Signature, CompileDiagnostic> {
    let invalid = || {
        error(
            span,
            "a step takes (Gesture, Integer) and returns an Integer record, or takes (State, Gesture, Integer) and returns (Integer record, State) with over [states]. Use a closed variant of labels for Gesture.",
        )
    };
    let DslType::Function {
        parameters,
        result,
        row,
    } = &core.ty
    else {
        return Err(invalid());
    };
    if !row.is_empty()
        || core
            .effects
            .iter()
            .any(|effect| *effect != EffectClass::Pure)
    {
        return Err(error(
            span,
            "the step function must handle its effects before returning outputs",
        ));
    }
    let (state, gestures, outputs) = match (stateful, parameters.as_slice(), result.as_ref()) {
        (false, [gesture, DslType::Integer], result) => (None, gesture, result),
        (true, [state, gesture, DslType::Integer], DslType::Tuple(items)) => {
            let [outputs, next] = items.as_slice() else {
                return Err(invalid());
            };
            if state != next || !portable_type(state) {
                return Err(error(
                    span,
                    "the next state must have the same closed data type as the input state",
                ));
            }
            (Some(state.clone()), gesture, outputs)
        }
        _ => return Err(invalid()),
    };
    let (
        DslType::Variant {
            alternatives,
            tail: None,
        },
        DslType::Record(outputs),
    ) = (gestures, outputs)
    else {
        return Err(invalid());
    };
    if !(1..=MAX_PERFORMANCE_GESTURES).contains(&alternatives.len())
        || !alternatives.values().all(|ty| *ty == DslType::Unit)
        || !(1..=MAX_PERFORMANCE_LANES).contains(&outputs.len())
        || !outputs.values().all(|ty| *ty == DslType::Integer)
    {
        return Err(invalid());
    }
    Ok(Signature {
        state,
        gestures: alternatives.keys().cloned().collect(),
        lanes: outputs.keys().cloned().collect(),
    })
}

fn validate_binding(
    program: &Program,
    source: &str,
    table: &PerformanceMacroTable,
    controls: &[PerformanceControl],
    outputs: &[PerformanceOutput],
    span: Span,
) -> Result<(), CompileDiagnostic> {
    let uses_cv = controls.iter().any(|control| control.cv.is_some());
    if uses_cv && (source != "audio" || controls.iter().any(|control| control.cv.is_none())) {
        return Err(error(
            span,
            "bind CV channels in a `route audio -> macro` block",
        ));
    }
    if !uses_cv
        && !program.statements.iter().any(|statement| match statement {
            Stmt::InputDecl { name, .. } | Stmt::DeviceDecl { name, .. } => name == source,
            _ => false,
        })
    {
        return Err(error(span, format!("unknown MIDI input `{source}`")));
    }
    let gestures = controls
        .iter()
        .map(|control| control.gesture.as_str())
        .collect::<BTreeSet<_>>();
    let lanes = outputs
        .iter()
        .map(|output| output.lane.as_str())
        .collect::<BTreeSet<_>>();
    if controls.len() != gestures.len()
        || gestures
            .into_iter()
            .ne(table.gestures.keys().map(String::as_str))
    {
        return Err(error(
            span,
            format!(
                "bind one input for each gesture ({})",
                table
                    .gestures
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
    }
    if outputs.len() != lanes.len() || lanes.into_iter().ne(table.lanes.iter().map(String::as_str))
    {
        return Err(error(
            span,
            format!(
                "give one destination for each lane ({})",
                table.lanes.join(", ")
            ),
        ));
    }
    for (index, control) in controls.iter().enumerate() {
        if let Some(cv) = control.cv {
            if !cv.is_valid() {
                return Err(error(
                    span,
                    "CV needs a one-based channel and distinct calibration points from -1 to 1",
                ));
            }
            if controls[..index]
                .iter()
                .any(|other| other.cv.is_some_and(|other| other.channel == cv.channel))
            {
                return Err(error(
                    span,
                    format!("CV channel {} matches more than one gesture", cv.channel),
                ));
            }
            continue;
        }
        let RouteFilter::Cc {
            number: number @ 0..=127,
            channel,
        } = control.filter
        else {
            return Err(error(
                span,
                "gesture inputs need a CC from 0 to 127 and an optional channel from 1 to 16",
            ));
        };
        if channel.is_some_and(|channel| !(1..=16).contains(&channel)) {
            return Err(error(span, "a gesture channel must be from 1 to 16"));
        }
        if controls[..index].iter().any(|other| matches!(
            other.filter, RouteFilter::Cc { number: cc, channel: other_channel }
            if cc == number && (channel.is_none() || other_channel.is_none() || channel == other_channel)
        )) {
            return Err(error(span, format!("CC {number} matches more than one gesture")));
        }
    }
    for output in outputs {
        match &output.target {
            RouteTarget::Param { .. } => {}
            RouteTarget::SceneBank { scenes } => {
                super::checked_effects::validate_scene_bank(program, scenes, span)?;
                let column = table
                    .lanes
                    .binary_search(&output.lane)
                    .expect("checked lane");
                if let Some(slot) = table.maximum(column)
                    && slot >= scenes.len()
                {
                    return Err(error(
                        span,
                        format!(
                            "lane `{}` can select slot {slot} from a bank of {} scenes",
                            output.lane,
                            scenes.len()
                        ),
                    ));
                }
            }
            _ => return Err(error(span, "macro lanes need a parameter or a scene bank")),
        }
    }
    Ok(())
}

fn error(span: Span, message: impl Into<String>) -> CompileDiagnostic {
    CompileDiagnostic::new("dsl.performance-macro", span, message)
}
