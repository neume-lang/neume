//! Set rows and row-tail substitution for checked requests.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::EffectClass;

/// Instances a callable may request and the scoped remainders it forwards.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct EffectRow {
    /// Statically known effect instances.
    pub instances: BTreeSet<String>,
    /// Named requests that must bypass a number of matching handler layers.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub masked: BTreeSet<(String, u16)>,
    /// Remainder names and the instances each remainder excludes.
    pub tails: BTreeMap<String, BTreeSet<String>>,
}

impl EffectRow {
    /// Whether the row closes over an empty set of requests.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty() && self.masked.is_empty() && self.tails.is_empty()
    }

    pub(super) fn from_effects(effects: &BTreeSet<EffectClass>) -> Self {
        let mut row = Self::default();
        for effect in effects {
            match effect {
                EffectClass::Operation(instance) => {
                    row.instances.insert(instance.clone());
                }
                EffectClass::MaskedOperation { instance, layers } => {
                    row.masked.insert((instance.clone(), *layers));
                }
                EffectClass::RowTail { name, lacks } => {
                    row.tails
                        .entry(name.clone())
                        .or_default()
                        .extend(lacks.iter().cloned());
                }
                _ => {}
            }
        }
        row
    }

    pub(super) fn into_effects(self) -> impl Iterator<Item = EffectClass> {
        self.instances
            .into_iter()
            .map(EffectClass::Operation)
            .chain(
                self.masked
                    .into_iter()
                    .map(|(instance, layers)| EffectClass::MaskedOperation { instance, layers }),
            )
            .chain(
                self.tails
                    .into_iter()
                    .map(|(name, lacks)| EffectClass::RowTail { name, lacks }),
            )
    }

    pub(super) fn excludes(&self, instance: &str) -> bool {
        !self.names_instance(instance) && !self.tail_may_contain(instance)
    }

    pub(super) fn names_instance(&self, instance: &str) -> bool {
        self.instances.contains(instance) || self.masked.iter().any(|(name, _)| name == instance)
    }

    pub(super) fn named_instances(&self) -> impl Iterator<Item = &String> {
        self.instances
            .iter()
            .chain(self.masked.iter().map(|(name, _)| name))
    }

    pub(super) fn tail_may_contain(&self, instance: &str) -> bool {
        self.tails.values().any(|lacks| !lacks.contains(instance))
    }

    pub(super) fn union(&mut self, other: &Self) {
        self.instances.extend(other.instances.iter().cloned());
        self.masked.extend(other.masked.iter().cloned());
        for (name, lacks) in &other.tails {
            self.tails
                .entry(name.clone())
                .or_default()
                .extend(lacks.iter().cloned());
        }
    }
}

impl fmt::Display for EffectRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let instances = self
            .instances
            .iter()
            .cloned()
            .chain(
                self.masked
                    .iter()
                    .map(|(instance, depth)| format!("mask {instance} ×{depth}")),
            )
            .collect::<Vec<_>>()
            .join(", ");
        write!(formatter, "!{{{instances}")?;
        for (index, (tail, lacks)) in self.tails.iter().enumerate() {
            let lacks = lacks
                .difference(&self.instances)
                .cloned()
                .collect::<Vec<_>>();
            if index > 0 || !instances.is_empty() {
                formatter.write_str(" ")?;
            }
            write!(formatter, "| {tail}")?;
            if !lacks.is_empty() {
                write!(formatter, " lacks {}", lacks.join(", "))?;
            }
        }
        formatter.write_str("}")
    }
}

pub(super) fn unify(
    expected: &EffectRow,
    actual: &EffectRow,
    bindings: &mut BTreeMap<String, EffectRow>,
) -> Result<(), String> {
    let mismatch = || format!("expected effects {expected}, found {actual}");
    if expected.tails.len() != 1 {
        return if expected == actual {
            Ok(())
        } else {
            Err(mismatch())
        };
    }
    let (tail, lacks) = expected.tails.first_key_value().expect("one tail");
    if !expected.instances.is_subset(&actual.instances)
        || !expected.masked.is_subset(&actual.masked)
    {
        return Err(mismatch());
    }
    let remaining = EffectRow {
        instances: actual
            .instances
            .difference(&expected.instances)
            .cloned()
            .collect(),
        masked: actual
            .masked
            .difference(&expected.masked)
            .cloned()
            .collect(),
        tails: actual.tails.clone(),
    };
    if let Some(instance) = lacks.iter().find(|instance| !remaining.excludes(instance)) {
        return Err(format!(
            "effect tail `{tail}` must lack `{instance}`, found {remaining}"
        ));
    }
    if let Some(previous) = bindings.get(tail) {
        if previous != &remaining {
            return Err(format!(
                "effect tail `{tail}` must agree in every argument, found {previous} and {remaining}"
            ));
        }
    } else {
        bindings.insert(tail.clone(), remaining);
    }
    Ok(())
}

pub(super) fn substitute(
    row: &EffectRow,
    bindings: &BTreeMap<String, EffectRow>,
) -> Result<EffectRow, String> {
    let mut instantiated = EffectRow {
        instances: row.instances.clone(),
        masked: row.masked.clone(),
        tails: BTreeMap::new(),
    };
    for (tail, lacks) in &row.tails {
        if let Some(actual) = bindings.get(tail) {
            if let Some(instance) = lacks.iter().find(|instance| !actual.excludes(instance)) {
                return Err(format!(
                    "effect tail `{tail}` must lack `{instance}`, found {actual}"
                ));
            }
            instantiated.union(actual);
        } else {
            instantiated.tails.insert(tail.clone(), lacks.clone());
        }
    }
    Ok(instantiated)
}
