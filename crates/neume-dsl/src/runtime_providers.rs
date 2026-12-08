//! Host-installed implementations of checked foreign effect clauses.

use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;
use std::sync::Arc;

use neume_package::{PackageValue, StableKey};

use crate::DslType;

/// Typed data carried across a foreign operation boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignOperationSignature {
    /// Positional argument types in source order.
    pub parameters: Vec<DslType>,
    /// Value returned to the suspended computation.
    pub result: DslType,
}

impl fmt::Display for ForeignOperationSignature {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parameters = self
            .parameters
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        write!(formatter, "({}) -> {}", parameters.join(", "), self.result)
    }
}

/// An invalid or duplicate runtime provider attachment.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RuntimeProviderError {
    /// Two implementations claim the same provider and handler key.
    #[error("provider `{provider}` already implements handler `{handler}`")]
    Duplicate {
        /// Provider identity.
        provider: StableKey,
        /// Handler identity within the provider.
        handler: StableKey,
    },
    /// The attachment needs at least one operation.
    #[error("foreign handler `{0}` has no operations")]
    EmptyHandler(StableKey),
    /// A clause exchanges a value unavailable at the portable data boundary.
    #[error("foreign handler `{handler}` operation `{operation}` needs portable data types")]
    NonPortable {
        /// Handler identity within the provider.
        handler: StableKey,
        /// Operation name.
        operation: String,
    },
}

type Invoke = dyn Fn(&str, &[PackageValue]) -> Result<PackageValue, String> + Send + Sync;

#[derive(Clone)]
pub(crate) struct ForeignBinding {
    pub(crate) operations: BTreeMap<String, ForeignOperationSignature>,
    pub(crate) invoke: Arc<Invoke>,
}

/// A caller-selected collection of runtime handlers, keyed by provider and handler.
///
/// Applications attach trusted functions before preparation and share the
/// resulting set by cloning it. Implementations must be deterministic and
/// bounded over their supplied data snapshot. The audio callback consumes
/// prepared results and has no access to these functions.
#[derive(Clone, Default)]
pub struct RuntimeProviders {
    providers: BTreeMap<StableKey, BTreeMap<StableKey, ForeignBinding>>,
}

pub(crate) static EMPTY_PROVIDERS: RuntimeProviders = RuntimeProviders::new();

impl fmt::Debug for RuntimeProviders {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_map()
            .entries(
                self.providers
                    .iter()
                    .map(|(provider, handlers)| (provider, handlers.keys().collect::<Vec<_>>())),
            )
            .finish()
    }
}

impl RuntimeProviders {
    /// Start with no runtime attachments.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            providers: BTreeMap::new(),
        }
    }

    /// Attach a typed handler implementation to a provider.
    ///
    /// The implementation receives the operation name and already-checked
    /// data arguments. It returns one value to resume with, or an error that
    /// rejects preparation. Attachments never enter the score or its codecs.
    pub fn bind(
        &mut self,
        provider: StableKey,
        handler: StableKey,
        operations: BTreeMap<String, ForeignOperationSignature>,
        invoke: impl Fn(&str, &[PackageValue]) -> Result<PackageValue, String> + Send + Sync + 'static,
    ) -> Result<(), RuntimeProviderError> {
        if operations.is_empty() {
            return Err(RuntimeProviderError::EmptyHandler(handler));
        }
        for (operation, signature) in &operations {
            if !signature.parameters.iter().all(portable_type) || !portable_type(&signature.result)
            {
                return Err(RuntimeProviderError::NonPortable {
                    handler,
                    operation: operation.clone(),
                });
            }
        }
        match self
            .providers
            .entry(provider.clone())
            .or_default()
            .entry(handler.clone())
        {
            Entry::Occupied(_) => Err(RuntimeProviderError::Duplicate { provider, handler }),
            Entry::Vacant(entry) => {
                entry.insert(ForeignBinding {
                    operations,
                    invoke: Arc::new(invoke),
                });
                Ok(())
            }
        }
    }

    pub(crate) fn get(&self, provider: &StableKey, handler: &StableKey) -> Option<&ForeignBinding> {
        self.providers.get(provider)?.get(handler)
    }
}

pub(crate) fn portable_type(ty: &DslType) -> bool {
    match ty {
        DslType::Unit | DslType::Bool | DslType::Integer | DslType::Text | DslType::Symbol => true,
        DslType::List(item) => portable_type(item),
        DslType::Tuple(items) => items.iter().all(portable_type),
        DslType::Record(fields)
        | DslType::Variant {
            alternatives: fields,
            tail: None,
        } => fields
            .iter()
            .all(|(label, ty)| StableKey::new(label.clone()).is_ok() && portable_type(ty)),
        _ => false,
    }
}

pub(crate) fn matches_value(ty: &DslType, value: &PackageValue) -> bool {
    matches_bounded(ty, value, &mut 4_096)
}

fn matches_bounded(ty: &DslType, value: &PackageValue, remaining: &mut usize) -> bool {
    let Some(rest) = remaining.checked_sub(1) else {
        return false;
    };
    *remaining = rest;
    match (ty, value) {
        (DslType::Unit, PackageValue::Unit)
        | (DslType::Bool, PackageValue::Bool(_))
        | (DslType::Integer, PackageValue::Integer(_))
        | (DslType::Text | DslType::Symbol, PackageValue::Text(_)) => true,
        (DslType::List(item), PackageValue::List(values)) => values
            .iter()
            .all(|value| matches_bounded(item, value, remaining)),
        (DslType::Tuple(items), PackageValue::List(values)) => {
            items.len() == values.len()
                && items
                    .iter()
                    .zip(values)
                    .all(|(ty, value)| matches_bounded(ty, value, remaining))
        }
        (DslType::Record(fields), PackageValue::Record(values)) => {
            fields.len() == values.len()
                && values.iter().all(|(key, value)| {
                    fields
                        .get(key.as_str())
                        .is_some_and(|ty| matches_bounded(ty, value, remaining))
                })
        }
        (
            DslType::Variant {
                alternatives,
                tail: None,
            },
            PackageValue::Variant { tag, value },
        ) => alternatives
            .get(tag.as_str())
            .is_some_and(|ty| matches_bounded(ty, value, remaining)),
        _ => false,
    }
}
