//! Type and row instantiation for structural calls.

use std::collections::BTreeMap;

use super::{DslType, EffectRow, effect_rows};

/// Row and value variables occupy separate namespaces.
#[derive(Default)]
pub(super) struct Substitutions {
    types: BTreeMap<String, DslType>,
    rows: BTreeMap<String, Row>,
    variants: BTreeMap<String, Row>,
    effects: BTreeMap<String, EffectRow>,
    instances: BTreeMap<String, String>,
}

pub(super) fn bind_instance_parameter(
    expected: &DslType,
    actual: &DslType,
    bindings: &mut Substitutions,
) -> Result<(), String> {
    let DslType::EffectInstance {
        interface,
        identity,
    } = expected
    else {
        return Ok(());
    };
    match actual {
        DslType::EffectInstance {
            interface: actual_interface,
            identity: actual_identity,
        } if interface == actual_interface => {
            if identity != actual_identity {
                bindings
                    .instances
                    .insert(identity.clone(), actual_identity.clone());
            }
            Ok(())
        }
        _ => Err(format!(
            "expected an instance of `{interface}`, found `{actual}`"
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    fields: BTreeMap<String, DslType>,
    tail: Option<String>,
}

impl Row {
    fn into_type(self) -> DslType {
        match self.tail {
            Some(tail) => DslType::OpenRecord {
                fields: self.fields,
                tail,
            },
            None => DslType::Record(self.fields),
        }
    }
}

pub(super) fn record_fields(ty: &DslType) -> Option<&BTreeMap<String, DslType>> {
    match ty {
        DslType::Record(fields) | DslType::OpenRecord { fields, .. } => Some(fields),
        _ => None,
    }
}

fn row_tail(ty: &DslType) -> Option<&str> {
    match ty {
        DslType::OpenRecord { tail, .. } => Some(tail),
        _ => None,
    }
}

pub(super) fn types_compatible(expected: &DslType, actual: &DslType) -> bool {
    unify(expected, actual, &mut Substitutions::default()).is_ok()
}

pub(super) fn unify(
    expected: &DslType,
    actual: &DslType,
    bindings: &mut Substitutions,
) -> Result<(), String> {
    unify_type(expected, actual, bindings, false)
}

fn unify_type(
    expected: &DslType,
    actual: &DslType,
    bindings: &mut Substitutions,
    rigid: bool,
) -> Result<(), String> {
    let mismatch = || format!("expected `{expected}`, found `{actual}`");
    match (expected, actual) {
        (DslType::HandlerAnswer, DslType::Variable(_) | DslType::Unknown) => Err(mismatch()),
        (DslType::Variable(name), actual) => {
            if let Some(previous) = bindings.types.get(name) {
                if (rigid && previous != actual) || (!rigid && !types_compatible(previous, actual))
                {
                    return Err(format!(
                        "type variable `{name}` was `{previous}` and cannot also be `{actual}`"
                    ));
                }
            } else {
                bindings.types.insert(name.clone(), actual.clone());
            }
            Ok(())
        }
        (_, DslType::Unknown | DslType::Variable(_))
            if rigid
                || record_fields(expected).is_some()
                || matches!(expected, DslType::Variant { .. }) =>
        {
            Err(mismatch())
        }
        (DslType::Unknown, _) | (_, DslType::Unknown | DslType::Variable(_)) => Ok(()),
        (DslType::List(left), DslType::List(right))
        | (DslType::Constraint(left), DslType::Constraint(right))
        | (DslType::Policy(left), DslType::Policy(right)) => {
            unify_type(left, right, bindings, rigid)
        }
        (DslType::Tuple(left), DslType::Tuple(right)) if left.len() == right.len() => {
            unify_each(left, right, bindings, rigid)
        }
        (
            DslType::Family {
                axis: left,
                item: expected,
            },
            DslType::Family {
                axis: right,
                item: actual,
            },
        ) if left == right => unify_type(expected, actual, bindings, rigid),
        (
            DslType::FamilyBy {
                axis: left,
                slots: expected,
            },
            DslType::FamilyBy {
                axis: right,
                slots: actual,
            },
        ) if left == right && expected.keys().eq(actual.keys()) => {
            for (expected, actual) in expected.values().zip(actual.values()) {
                unify_type(expected, actual, bindings, rigid)?;
            }
            Ok(())
        }
        (
            DslType::Lens {
                whole: left_whole,
                part: left_part,
            },
            DslType::Lens {
                whole: right_whole,
                part: right_part,
            },
        ) => {
            let whole = substitute(left_whole, bindings)?;
            let part = substitute(left_part, bindings)?;
            if closed(&whole) && closed(&part) {
                // A generic lens argument can specialize to the concrete
                // whole, but a lens must both read and write its exact types.
                let mut argument = Substitutions::default();
                unify_type(right_whole, &whole, &mut argument, true)?;
                unify_type(right_part, &part, &mut argument, true)?;
                if substitute(right_whole, &argument)? == whole
                    && substitute(right_part, &argument)? == part
                {
                    return Ok(());
                }
            } else {
                unify_type(&whole, right_whole, bindings, true)?;
                unify_type(&part, right_part, bindings, true)?;
                if substitute(left_whole, bindings)? == **right_whole
                    && substitute(left_part, bindings)? == **right_part
                {
                    return Ok(());
                }
            }
            Err(mismatch())
        }
        (
            DslType::Function {
                parameters: left,
                result: left_result,
                row: left_row,
            },
            DslType::Function {
                parameters: right,
                result: right_result,
                row: right_row,
            },
        ) if left.len() == right.len() => {
            let mut renamed = Substitutions::default();
            for (promised, accepted) in left.iter().zip(right) {
                bind_instance_parameter(promised, accepted, &mut renamed)?;
            }
            if !renamed.instances.is_empty() {
                return unify_type(&substitute(expected, &renamed)?, actual, bindings, rigid);
            }
            effect_rows::unify(left_row, right_row, &mut bindings.effects)?;
            for (promised, accepted) in left.iter().zip(right) {
                if closed(promised) && closed(accepted) {
                    unify_type(accepted, promised, bindings, true)?;
                } else if matches!(promised, DslType::Variant { .. })
                    || matches!(accepted, DslType::Variant { .. })
                {
                    if promised != accepted {
                        return Err(format!(
                            "function parameter `{accepted}` does not match `{promised}`"
                        ));
                    }
                } else {
                    unify_type(promised, accepted, bindings, rigid)?;
                }
            }
            unify_type(left_result, right_result, bindings, rigid)
        }
        (
            DslType::Variant { alternatives, tail },
            DslType::Variant {
                alternatives: found,
                tail: found_tail,
            },
        ) => {
            let mut remaining = BTreeMap::new();
            for (label, actual) in found {
                if let Some(expected) = alternatives.get(label) {
                    unify_type(expected, actual, bindings, true)
                        .map_err(|detail| format!("variant alternative `:{label}`: {detail}"))?;
                } else if tail.is_some() {
                    remaining.insert(label.clone(), actual.clone());
                } else {
                    return Err(format!(
                        "variant `{expected}` has no alternative `:{label}`"
                    ));
                }
            }
            if let Some(tail) = tail {
                let row = Row {
                    fields: remaining,
                    tail: found_tail.clone(),
                };
                if let Some(previous) = bindings.variants.get(tail) {
                    if previous != &row {
                        return Err(format!(
                            "variant row `{tail}` must be the same at each argument"
                        ));
                    }
                } else {
                    bindings.variants.insert(tail.clone(), row);
                }
                Ok(())
            } else if found_tail.is_none() {
                Ok(())
            } else {
                Err(format!(
                    "open variant `{actual}` does not fit closed variant `{expected}`"
                ))
            }
        }
        (
            DslType::Transform {
                source: left,
                target: left_result,
            },
            DslType::Transform {
                source: right,
                target: right_result,
            },
        )
        | (
            DslType::Realizer {
                source: left,
                target: left_result,
            },
            DslType::Realizer {
                source: right,
                target: right_result,
            },
        )
        | (
            DslType::RealizationRequest {
                source: left,
                target: left_result,
            },
            DslType::RealizationRequest {
                source: right,
                target: right_result,
            },
        ) => {
            unify_type(left, right, bindings, rigid)?;
            unify_type(left_result, right_result, bindings, rigid)
        }
        _ if record_fields(expected).is_some() && record_fields(actual).is_some() => {
            unify_rows(expected, actual, bindings)
        }
        _ if expected == actual => Ok(()),
        _ => Err(mismatch()),
    }
}

fn unify_each(
    left: &[DslType],
    right: &[DslType],
    bindings: &mut Substitutions,
    rigid: bool,
) -> Result<(), String> {
    for (left, right) in left.iter().zip(right) {
        unify_type(left, right, bindings, rigid)?;
    }
    Ok(())
}

fn unify_rows(
    expected: &DslType,
    actual: &DslType,
    bindings: &mut Substitutions,
) -> Result<(), String> {
    let required = record_fields(expected).expect("expected record");
    let mut remaining = record_fields(actual).expect("actual record").clone();
    for (label, ty) in required {
        let found = remaining
            .remove(label)
            .ok_or_else(|| format!("missing record field `{label}` in `{actual}`"))?;
        unify_type(ty, &found, bindings, true)
            .map_err(|detail| format!("record field `{label}`: {detail}"))?;
    }
    let row = Row {
        fields: remaining,
        tail: row_tail(actual).map(str::to_owned),
    };
    match row_tail(expected) {
        Some(tail) => {
            if let Some(previous) = bindings.rows.get(tail) {
                if previous != &row {
                    return Err(format!(
                        "row `{tail}` must be the same at each argument, found `{}` and `{}`",
                        previous.clone().into_type(),
                        row.into_type()
                    ));
                }
            } else {
                bindings.rows.insert(tail.to_owned(), row);
            }
            Ok(())
        }
        None if row.fields.is_empty() && row.tail.is_none() => Ok(()),
        None => Err(format!(
            "closed record `{expected}` has extra fields in `{actual}`"
        )),
    }
}

pub(super) fn substitute(ty: &DslType, bindings: &Substitutions) -> Result<DslType, String> {
    substitute_type(ty, bindings, &bindings.effects)
}

pub(super) fn contextual_callback(
    ty: &DslType,
    bindings: &Substitutions,
) -> Result<DslType, String> {
    // Keep tail binders scoped to the callee until every argument is checked.
    substitute_type(ty, bindings, &BTreeMap::new())
}

fn substitute_type(
    ty: &DslType,
    bindings: &Substitutions,
    effects: &BTreeMap<String, EffectRow>,
) -> Result<DslType, String> {
    let boxed = |ty| substitute_type(ty, bindings, effects).map(Box::new);
    let list = |tys: &[DslType]| {
        tys.iter()
            .map(|ty| substitute_type(ty, bindings, effects))
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(match ty {
        DslType::Variable(name) => bindings.types.get(name).unwrap_or(ty).clone(),
        DslType::List(item) => DslType::List(boxed(item)?),
        DslType::Tuple(items) => DslType::Tuple(list(items)?),
        DslType::Family { axis, item } => DslType::Family {
            axis: axis.clone(),
            item: boxed(item)?,
        },
        DslType::FamilyBy { axis, slots } => DslType::FamilyBy {
            axis: axis.clone(),
            slots: slots
                .iter()
                .map(|(label, ty)| Ok((label.clone(), substitute_type(ty, bindings, effects)?)))
                .collect::<Result<_, String>>()?,
        },
        DslType::Transform { source, target } => DslType::Transform {
            source: boxed(source)?,
            target: boxed(target)?,
        },
        DslType::Lens { whole, part } => DslType::Lens {
            whole: boxed(whole)?,
            part: boxed(part)?,
        },
        DslType::Constraint(source) => DslType::Constraint(boxed(source)?),
        DslType::Policy(source) => DslType::Policy(boxed(source)?),
        DslType::Realizer { source, target } => DslType::Realizer {
            source: boxed(source)?,
            target: boxed(target)?,
        },
        DslType::RealizationRequest { source, target } => DslType::RealizationRequest {
            source: boxed(source)?,
            target: boxed(target)?,
        },
        DslType::Function {
            parameters,
            result,
            row,
        } => DslType::Function {
            parameters: list(parameters)?,
            result: boxed(result)?,
            row: instantiate_effects(row, &bindings.instances, effects)?,
        },
        DslType::EffectInstance {
            interface,
            identity,
        } => DslType::EffectInstance {
            interface: interface.clone(),
            identity: bindings.instances.get(identity).unwrap_or(identity).clone(),
        },
        DslType::Handler {
            instance,
            answer,
            row,
            forward,
        } => DslType::Handler {
            instance: bindings.instances.get(instance).unwrap_or(instance).clone(),
            answer: answer.as_ref().map(|answer| boxed(answer)).transpose()?,
            row: instantiate_effects(row, &bindings.instances, effects)?,
            forward: forward.clone(),
        },
        DslType::HandlerStack(layers) => DslType::HandlerStack(list(layers)?),
        DslType::Variant { alternatives, tail } => {
            let mut alternatives = alternatives
                .iter()
                .map(|(label, ty)| Ok((label.clone(), substitute_type(ty, bindings, effects)?)))
                .collect::<Result<BTreeMap<_, _>, String>>()?;
            let mut tail = tail.clone();
            if let Some(name) = &tail
                && let Some(row) = bindings.variants.get(name)
            {
                for (label, ty) in &row.fields {
                    if alternatives.insert(label.clone(), ty.clone()).is_some() {
                        return Err(format!(
                            "row `{name}` supplies alternative `:{label}` twice"
                        ));
                    }
                }
                tail.clone_from(&row.tail);
            }
            DslType::Variant { alternatives, tail }
        }
        DslType::Record(fields) | DslType::OpenRecord { fields, .. } => {
            let mut row = Row {
                fields: fields
                    .iter()
                    .map(|(name, ty)| Ok((name.clone(), substitute_type(ty, bindings, effects)?)))
                    .collect::<Result<_, String>>()?,
                tail: row_tail(ty).map(str::to_owned),
            };
            if let Some(tail) = &row.tail
                && let Some(rest) = bindings.rows.get(tail)
            {
                for (name, ty) in &rest.fields {
                    if row.fields.insert(name.clone(), ty.clone()).is_some() {
                        return Err(format!("row `{tail}` supplies field `{name}` twice"));
                    }
                }
                row.tail.clone_from(&rest.tail);
            }
            row.into_type()
        }
        _ => ty.clone(),
    })
}

pub(super) fn substitute_effects(
    row: &EffectRow,
    bindings: &Substitutions,
) -> Result<EffectRow, String> {
    instantiate_effects(row, &bindings.instances, &bindings.effects)
}

fn instantiate_effects(
    row: &EffectRow,
    instances: &BTreeMap<String, String>,
    tails: &BTreeMap<String, EffectRow>,
) -> Result<EffectRow, String> {
    if instances.is_empty() {
        return effect_rows::substitute(row, tails);
    }
    let remap = |name: &String| instances.get(name).unwrap_or(name).clone();
    let row = EffectRow {
        instances: row.instances.iter().map(remap).collect(),
        masked: row
            .masked
            .iter()
            .map(|(name, layers)| (remap(name), *layers))
            .collect(),
        tails: row
            .tails
            .iter()
            .map(|(name, lacks)| (name.clone(), lacks.iter().map(remap).collect()))
            .collect(),
    };
    effect_rows::substitute(&row, tails)
}

pub(super) fn closed(ty: &DslType) -> bool {
    match ty {
        DslType::Unknown
        | DslType::Variable(_)
        | DslType::OpenRecord { .. }
        | DslType::HandlerAnswer => false,
        DslType::List(item)
        | DslType::Constraint(item)
        | DslType::Policy(item)
        | DslType::Family { item, .. } => closed(item),
        DslType::Tuple(items) | DslType::HandlerStack(items) => items.iter().all(closed),
        DslType::FamilyBy { slots, .. } => slots.values().all(closed),
        DslType::Record(fields) => fields.values().all(closed),
        DslType::Variant { alternatives, tail } => {
            tail.is_none() && alternatives.values().all(closed)
        }
        DslType::Lens { whole, part } => closed(whole) && closed(part),
        DslType::Transform { source, target }
        | DslType::Realizer { source, target }
        | DslType::RealizationRequest { source, target } => closed(source) && closed(target),
        DslType::Function {
            parameters,
            result,
            row,
        } => row.tails.is_empty() && parameters.iter().all(closed) && closed(result),
        DslType::Handler { answer, row, .. } => {
            row.tails.is_empty() && answer.as_deref().is_none_or(closed)
        }
        _ => true,
    }
}
