//! Nominal finite domains and checked maps between ordered musical indices.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Largest axis admitted during score preparation.
pub const MAX_AXIS_POINTS: usize = 128;

/// Invalid finite domain, index, or map.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FiniteError {
    /// Axis cardinality exceeds the supported range.
    #[error("axis `{name}` needs 1 to {MAX_AXIS_POINTS} labels, found {count}")]
    Cardinality {
        /// Axis name.
        name: String,
        /// Cardinality supplied by the author.
        count: usize,
    },
    /// Axis labels identify points uniquely.
    #[error("axis `{axis}` repeats label `:{label}`")]
    Duplicate {
        /// Axis name.
        axis: String,
        /// Repeated label.
        label: String,
    },
    /// A label is absent from its axis.
    #[error("axis `{axis}` has no label `:{label}`")]
    UnknownLabel {
        /// Axis name.
        axis: String,
        /// Requested label.
        label: String,
    },
    /// An offset lies outside its axis.
    #[error("offset {offset} is outside axis `{axis}`")]
    Offset {
        /// Axis name.
        axis: String,
        /// Requested zero-based offset.
        offset: usize,
    },
    /// A map or family is missing slots or has extra entries.
    #[error("axis `{axis}` needs {expected} entries, found {actual}")]
    Arity {
        /// Axis name.
        axis: String,
        /// Number of slots in its declaration.
        expected: usize,
        /// Number of entries supplied.
        actual: usize,
    },
    /// The shared axis in a composition differs.
    #[error("cannot compose through axes `{first}` and `{second}`")]
    Composition {
        /// First map's target.
        first: String,
        /// Second map's source.
        second: String,
    },
}

/// A finite domain. Its name and ordered labels determine its identity.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "AxisWire", into = "AxisWire")]
pub struct FiniteAxis {
    name: String,
    labels: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct AxisWire {
    name: String,
    labels: Vec<String>,
}

impl TryFrom<AxisWire> for FiniteAxis {
    type Error = FiniteError;

    fn try_from(wire: AxisWire) -> Result<Self, Self::Error> {
        Self::new(wire.name, wire.labels)
    }
}

impl From<FiniteAxis> for AxisWire {
    fn from(axis: FiniteAxis) -> Self {
        Self {
            name: axis.name,
            labels: axis.labels,
        }
    }
}

impl FiniteAxis {
    /// Declare a domain with points in the given order.
    ///
    /// # Errors
    /// Returns an error for an unsupported cardinality or a repeated label.
    pub fn new(name: String, labels: Vec<String>) -> Result<Self, FiniteError> {
        if !(1..=MAX_AXIS_POINTS).contains(&labels.len()) {
            return Err(FiniteError::Cardinality {
                name,
                count: labels.len(),
            });
        }
        let mut seen = BTreeSet::new();
        for label in &labels {
            if !seen.insert(label.as_str()) {
                return Err(FiniteError::Duplicate {
                    axis: name,
                    label: label.clone(),
                });
            }
        }
        Ok(Self { name, labels })
    }

    /// Return the nominal name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Return the points in declaration order.
    #[must_use]
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// Resolve a label to a position in this axis.
    ///
    /// # Errors
    /// Returns an error if the label does not belong to the axis.
    pub fn offset(&self, label: &str) -> Result<usize, FiniteError> {
        self.labels
            .iter()
            .position(|name| name == label)
            .ok_or_else(|| FiniteError::UnknownLabel {
                axis: self.name.clone(),
                label: label.to_owned(),
            })
    }

    /// Check a position against this axis.
    ///
    /// # Errors
    /// Returns an error if the offset is outside the axis.
    pub fn check_offset(&self, offset: usize) -> Result<(), FiniteError> {
        if offset < self.labels.len() {
            Ok(())
        } else {
            Err(FiniteError::Offset {
                axis: self.name.clone(),
                offset,
            })
        }
    }

    /// Check the size of a table over this axis.
    ///
    /// # Errors
    /// Returns an error if the table size differs from the axis cardinality.
    pub fn check_arity(&self, actual: usize) -> Result<(), FiniteError> {
        if actual == self.labels.len() {
            Ok(())
        } else {
            Err(FiniteError::Arity {
                axis: self.name.clone(),
                expected: self.labels.len(),
                actual,
            })
        }
    }
}

/// A total map. Each source position has exactly one image in the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexMap<'a> {
    source: &'a FiniteAxis,
    target: &'a FiniteAxis,
    offsets: Vec<usize>,
}

impl<'a> IndexMap<'a> {
    /// Check a total map's size and all target positions.
    ///
    /// # Errors
    /// Returns an error if an image is missing, extra, or outside the target.
    pub fn new(
        source: &'a FiniteAxis,
        target: &'a FiniteAxis,
        offsets: Vec<usize>,
    ) -> Result<Self, FiniteError> {
        source.check_arity(offsets.len())?;
        for &offset in &offsets {
            target.check_offset(offset)?;
        }
        Ok(Self {
            source,
            target,
            offsets,
        })
    }

    /// Return the images in source order.
    #[must_use]
    pub fn offsets(&self) -> &[usize] {
        &self.offsets
    }

    /// Follow this map by another map with a matching source axis.
    ///
    /// # Errors
    /// Returns an error if the first target differs from the second source.
    pub fn then(&self, next: &Self) -> Result<Self, FiniteError> {
        if self.target != next.source {
            return Err(FiniteError::Composition {
                first: self.target.name.clone(),
                second: next.source.name.clone(),
            });
        }
        Self::new(
            self.source,
            next.target,
            self.offsets
                .iter()
                .map(|&offset| next.offsets[offset])
                .collect(),
        )
    }

    /// Read target entries in source order, retaining any repeated images.
    ///
    /// # Errors
    /// Returns an error if the supplied table does not cover the target axis.
    pub fn pull_back<T: Clone>(&self, target: &[T]) -> Result<Vec<T>, FiniteError> {
        self.target.check_arity(target.len())?;
        Ok(self
            .offsets
            .iter()
            .map(|&offset| target[offset].clone())
            .collect())
    }
}
