//! Lower a bus reference and its pipes to one typed routing description.

use std::collections::{BTreeMap, BTreeSet};

use neume_bus::PortKind;
use neume_dsp::insert::{EffectKind, InsertEffect};
use neume_synth::{DRUM_CHANNEL, DrumKind, presets};

use crate::ast::{AttrEntry, AttrValue, BusBody, BusTarget, Expr, KwArg, Program, Span, Stmt};

/// The destination and ordered processing selected for a named bus.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedBus {
    /// Name of the original target declaration.
    pub source: String,
    /// Name of the bus whose audio source owns the insert chain.
    pub owner: String,
    /// Concrete target, inherited through references.
    pub target: BusTarget,
    /// Original target attributes, such as an OSC endpoint.
    pub target_attrs: Vec<AttrEntry>,
    /// Explicit zero-based MIDI channel, inherited unless overridden.
    pub channel: Option<u8>,
    /// Authored stroke overrides keyed by General MIDI percussion note.
    pub drum_kit: BTreeMap<u8, DrumKind>,
    /// Pattern transformations applied to scheduled events, in order.
    pub transforms: Vec<Expr>,
    /// Audio inserts applied by the mixer, in order.
    pub inserts: Vec<EffectKind>,
}

impl ResolvedBus {
    /// Audio-producing targets can host a post-instrument insert chain.
    #[must_use]
    pub fn produces_audio(&self) -> bool {
        matches!(
            self.target.kind,
            PortKind::Synth | PortKind::Vst3 | PortKind::Clap
        )
    }
}

/// Source-positioned error in a bus declaration.
#[derive(Debug, thiserror::Error)]
#[error("bus '{bus}': {detail}")]
pub struct BusProjectionError {
    /// Declared name.
    pub bus: String,
    /// Invalid reference or stage.
    pub detail: String,
    /// Source range of the failing declaration or pipeline stage.
    pub span: Span,
}

/// Resolve bus declarations in source order.
///
/// A pipeline starts with a previously declared bus and contains named
/// pattern operations followed by any audio inserts. A bare reference
/// inherits the existing bus unchanged.
///
/// # Errors
///
/// Reports a duplicate name, unresolved reference, unsupported expression,
/// or invalid audio insert. Pattern operations are validated by the scheduler.
pub fn resolve_buses(
    program: &Program,
) -> Result<BTreeMap<String, ResolvedBus>, BusProjectionError> {
    let mut buses = BTreeMap::<String, ResolvedBus>::new();
    for stmt in &program.statements {
        let Stmt::BusDecl {
            name,
            body,
            attrs,
            span,
        } = stmt
        else {
            continue;
        };
        let error = |detail: String, site: Option<Span>| BusProjectionError {
            bus: name.clone(),
            detail,
            span: site.unwrap_or(*span),
        };
        if buses.contains_key(name) {
            return Err(error("bus is already declared".to_owned(), None));
        }
        let channel = attrs.iter().rev().find_map(|attr| match &attr.value {
            AttrValue::Integer(n) if attr.key == "ch" => {
                (1..=16).contains(n).then(|| (n - 1) as u8)
            }
            _ => None,
        });
        let mut resolved = match body {
            BusBody::Target(target) => ResolvedBus {
                source: name.clone(),
                owner: name.clone(),
                target: target.clone(),
                target_attrs: attrs.clone(),
                channel,
                drum_kit: BTreeMap::new(),
                transforms: Vec::new(),
                inserts: Vec::new(),
            },
            BusBody::Kit { strokes } => {
                let mut drum_kit = BTreeMap::new();
                for stroke in strokes {
                    let key = crate::drum_pitch(&stroke.name).ok_or_else(|| {
                        error(format!("unknown drum stroke '{}'", stroke.name), None)
                    })?;
                    let kind = presets::drum_kind(&stroke.preset).ok_or_else(|| {
                        error(
                            format!(
                                "stroke '{}' needs an individual drum preset, got '{}'",
                                stroke.name, stroke.preset
                            ),
                            None,
                        )
                    })?;
                    if drum_kit.insert(key, kind).is_some() {
                        return Err(error(
                            format!("drum stroke '{}' is mapped more than once", stroke.name),
                            None,
                        ));
                    }
                }
                ResolvedBus {
                    source: name.clone(),
                    owner: name.clone(),
                    target: BusTarget {
                        kind: PortKind::Synth,
                        value: "default".into(),
                        plugin: None,
                        preset: None,
                    },
                    target_attrs: attrs.clone(),
                    channel: Some(DRUM_CHANNEL),
                    drum_kit,
                    transforms: Vec::new(),
                    inserts: Vec::new(),
                }
            }
            BusBody::Projection(expr) => {
                let (source, stages) =
                    pipe_stages(expr).map_err(|detail| error(detail, expr.span()))?;
                let mut bus = buses.get(source).cloned().ok_or_else(|| {
                    error(
                        format!("source bus '{source}' must be declared before this projection"),
                        expr.span(),
                    )
                })?;
                let separate_channel = channel.is_some() && channel != bus.channel;
                let previous_inserts = bus.inserts.len();
                for stage in stages {
                    let (operation, args, kwargs) = stage_call(stage).ok_or_else(|| {
                        error(
                            "expected a named transform or insert effect".to_owned(),
                            stage.span(),
                        )
                    })?;
                    if let Some(insert) = InsertEffect::from_tag(operation) {
                        if !bus.produces_audio() {
                            return Err(error(
                                format!("audio insert '{operation}' needs a synth or plugin bus"),
                                stage.span(),
                            ));
                        }
                        if !args.is_empty() {
                            return Err(error(
                                format!("audio insert '{operation}' takes named parameters"),
                                stage.span(),
                            ));
                        }
                        let params = insert_parameters(kwargs).map_err(|detail| {
                            error(
                                format!("audio insert '{operation}': {detail}"),
                                stage.span(),
                            )
                        })?;
                        bus.inserts.push(
                            insert
                                .configure(&params)
                                .map_err(|cause| error(cause.to_string(), stage.span()))?,
                        );
                    } else {
                        if !bus.inserts.is_empty() {
                            return Err(error(
                                format!(
                                    "pattern transform '{operation}' must precede audio inserts"
                                ),
                                stage.span(),
                            ));
                        }
                        bus.transforms.push(stage.clone());
                    }
                }
                if bus.produces_audio()
                    && (separate_channel || previous_inserts != bus.inserts.len())
                {
                    bus.owner.clone_from(name);
                }
                bus
            }
        };
        if !resolved.drum_kit.is_empty() && channel.is_some_and(|ch| ch != DRUM_CHANNEL) {
            return Err(error(
                "a configured drum kit uses MIDI channel 10".into(),
                None,
            ));
        }
        resolved.channel = channel.or(resolved.channel);
        buses.insert(name.clone(), resolved);
    }
    Ok(buses)
}

fn pipe_stages(expr: &Expr) -> Result<(&str, Vec<&Expr>), String> {
    let mut stages = Vec::new();
    let mut source = expr;
    while let Expr::Pipe { left, right, .. } = source {
        stages.push(right.as_ref());
        source = left;
    }
    stages.reverse();
    let Expr::Identifier { name, .. } = source else {
        return Err("a projection must start with a declared bus name".to_owned());
    };
    Ok((name, stages))
}

pub(crate) fn stage_call(expr: &Expr) -> Option<(&str, &[Expr], &[KwArg])> {
    match expr {
        Expr::Call {
            func, args, kwargs, ..
        } => Some((func, args, kwargs)),
        Expr::Identifier { name, .. } => Some((name, &[], &[])),
        _ => None,
    }
}

/// Convert scalar insert parameters to the same units used by the mixer.
///
/// # Errors
///
/// Returns a diagnostic for duplicate or nonnumeric parameters.
fn insert_parameters(kwargs: &[KwArg]) -> Result<Vec<(&str, f32)>, String> {
    let mut seen = BTreeSet::new();
    kwargs
        .iter()
        .map(|kwarg| {
            let key = kwarg.key.as_str();
            if !seen.insert(key) {
                return Err(format!("duplicate parameter '{key}'"));
            }
            let value = effect_parameter_value(&kwarg.value)
                .ok_or_else(|| format!("parameter '{key}' must be a finite numeric value"))?;
            Ok((key, value))
        })
        .collect()
}

/// Convert an effect parameter literal to finite scalar units. Milliseconds
/// become seconds and a leading minus negates the scalar.
#[must_use]
pub fn effect_parameter_value(expr: &Expr) -> Option<f32> {
    let value = match expr {
        Expr::Number { value, unit, .. } if unit == "ms" => *value as f32 / 1000.0,
        Expr::Number { value, .. } => *value as f32,
        Expr::Unary { op, operand } if op == "-" => -effect_parameter_value(operand)?,
        _ => return None,
    };
    value.is_finite().then_some(value)
}
