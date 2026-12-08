//! Typed mutation sites and total expression-path substitution.

use std::collections::BTreeSet;

use neume_dsl::{DoStmt, Expr};
use neume_pattern_transform::PatternTransformRegistry;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Child-index path into an [`Expr`] tree.
///
/// Binary forms expose left/primary children before right/secondary children.
/// Calls expose positional arguments followed by keyword values. Match forms
/// expose the scrutinee followed by case bodies, and record/do forms preserve
/// source order.
pub type ExprPath = Vec<usize>;

/// One typed mutable locus in a voice expression.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Knob {
    /// Replace a numeric literal inside inclusive bounds.
    NumArg {
        /// Path to an [`Expr::Number`].
        path: ExprPath,
        /// Inclusive lower bound.
        lo: f64,
        /// Inclusive upper bound.
        hi: f64,
    },
    /// Replace a numeric seed literal.
    Seed {
        /// Path to an [`Expr::Number`].
        path: ExprPath,
    },
    /// Replace a call or identifier transform name from a declared pool.
    TransformSwap {
        /// Path to an [`Expr::Call`] or [`Expr::Identifier`].
        path: ExprPath,
        /// Allowed registered transform names.
        pool: Vec<String>,
    },
    /// Permute a `compose(...)`, binary composition, or pipe node.
    Reorder {
        /// Path to the reorderable expression.
        path: ExprPath,
    },
}

impl Knob {
    /// Expression path addressed by this knob.
    #[must_use]
    pub fn path(&self) -> &ExprPath {
        match self {
            Self::NumArg { path, .. }
            | Self::Seed { path }
            | Self::TransformSwap { path, .. }
            | Self::Reorder { path } => path,
        }
    }
}

/// Concrete substitution for one [`Knob`].
#[derive(Clone, Debug, PartialEq)]
pub enum KnobValue {
    /// Numeric argument value.
    Number(f64),
    /// Unsigned seed.
    Seed(u64),
    /// PatternTransform registry name.
    PatternTransform(String),
    /// New child order, expressed as old indices in new order.
    Order(Vec<usize>),
}

/// A base voice expression plus its explicitly mutable loci.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Genome {
    /// Unmodified voice body.
    pub base: Expr,
    /// Typed mutation sites.
    pub knobs: Vec<Knob>,
}

impl Genome {
    /// Construct a genome and validate every path, bound, and pool.
    pub fn new(base: Expr, knobs: Vec<Knob>) -> Result<Self, GenomeError> {
        let genome = Self { base, knobs };
        genome.validate()?;
        Ok(genome)
    }

    /// Validate structural invariants without restricting transform pools to
    /// built-ins. This permits programs to steer user-defined transforms.
    pub fn validate(&self) -> Result<(), GenomeError> {
        let mut paths = BTreeSet::new();
        for (index, knob) in self.knobs.iter().enumerate() {
            if !paths.insert(knob.path().clone()) {
                return Err(GenomeError::DuplicatePath {
                    path: knob.path().clone(),
                });
            }
            let node =
                at_path(&self.base, knob.path()).ok_or_else(|| GenomeError::InvalidPath {
                    knob: index,
                    path: knob.path().clone(),
                })?;
            match knob {
                Knob::NumArg { lo, hi, .. } => {
                    if !lo.is_finite() || !hi.is_finite() || lo > hi {
                        return Err(GenomeError::InvalidBounds {
                            knob: index,
                            lo: *lo,
                            hi: *hi,
                        });
                    }
                    if !matches!(node, Expr::Number { .. }) {
                        return Err(GenomeError::WrongNode {
                            knob: index,
                            expected: "number",
                            actual: form_name(node),
                        });
                    }
                    let Expr::Number { value, .. } = node else {
                        unreachable!("checked above")
                    };
                    if value < lo || value > hi {
                        return Err(GenomeError::NumberOutOfBounds {
                            knob: index,
                            value: *value,
                            lo: *lo,
                            hi: *hi,
                        });
                    }
                }
                Knob::Seed { .. } => {
                    if !matches!(node, Expr::Number { .. }) {
                        return Err(GenomeError::WrongNode {
                            knob: index,
                            expected: "number",
                            actual: form_name(node),
                        });
                    }
                }
                Knob::TransformSwap { pool, .. } => {
                    if pool.is_empty() {
                        return Err(GenomeError::EmptyTransformPool { knob: index });
                    }
                    if pool.iter().any(|name| name.trim().is_empty()) {
                        return Err(GenomeError::EmptyTransformName { knob: index });
                    }
                    if !matches!(node, Expr::Call { .. } | Expr::Identifier { .. }) {
                        return Err(GenomeError::WrongNode {
                            knob: index,
                            expected: "call or identifier",
                            actual: form_name(node),
                        });
                    }
                    let current = match node {
                        Expr::Call { func, .. } => func,
                        Expr::Identifier { name, .. } => name,
                        _ => unreachable!("checked above"),
                    };
                    if !pool.contains(current) {
                        return Err(GenomeError::TransformOutsidePool {
                            knob: index,
                            name: current.clone(),
                        });
                    }
                }
                Knob::Reorder { .. } => {
                    let reorderable = match node {
                        Expr::Compose { .. } | Expr::Pipe { .. } => true,
                        Expr::Call { func, .. } => func == "compose",
                        _ => false,
                    };
                    if !reorderable {
                        return Err(GenomeError::WrongNode {
                            knob: index,
                            expected: "compose call, composition, or pipe",
                            actual: form_name(node),
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// Check that every transform-swap pool name is present in a registry.
    ///
    /// User-defined program transforms should be inserted into the registry before
    /// this optional validation pass.
    pub fn validate_transforms(
        &self,
        registry: &PatternTransformRegistry,
    ) -> Result<(), GenomeError> {
        for (knob, value) in self.knobs.iter().enumerate() {
            if let Knob::TransformSwap { pool, .. } = value {
                for name in pool {
                    if registry.get(name).is_none() {
                        return Err(GenomeError::UnknownTransform {
                            knob,
                            name: name.clone(),
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// Apply one typed substitution and return a new expression.
    pub fn substitute(&self, knob: usize, value: KnobValue) -> Result<Expr, GenomeError> {
        self.validate()?;
        let selected = self
            .knobs
            .get(knob)
            .ok_or(GenomeError::UnknownKnob { knob })?;
        let mut expression = self.base.clone();
        apply_value(
            at_path_mut(&mut expression, selected.path()).expect("validated path exists"),
            selected,
            value,
            knob,
        )?;
        Ok(expression)
    }

    /// Apply one value per knob.
    ///
    /// Scalar substitutions run before structural reorderings so paths keep
    /// addressing the loci of the declared base tree.
    pub fn realize(&self, values: &[KnobValue]) -> Result<Expr, GenomeError> {
        self.validate()?;
        if values.len() != self.knobs.len() {
            return Err(GenomeError::ValueCount {
                expected: self.knobs.len(),
                actual: values.len(),
            });
        }
        let mut expression = self.base.clone();
        let mut order = (0..self.knobs.len()).collect::<Vec<_>>();
        order.sort_by_key(|index| {
            let knob = &self.knobs[*index];
            (
                matches!(knob, Knob::Reorder { .. }),
                std::cmp::Reverse(knob.path().len()),
            )
        });
        for knob in order {
            let selected = &self.knobs[knob];
            let value = &values[knob];
            let node =
                at_path_mut(&mut expression, selected.path()).expect("validated path exists");
            apply_value(node, selected, value.clone(), knob)?;
        }
        Ok(expression)
    }
}

fn apply_value(
    node: &mut Expr,
    knob: &Knob,
    value: KnobValue,
    knob_index: usize,
) -> Result<(), GenomeError> {
    match (knob, value) {
        (Knob::NumArg { lo, hi, .. }, KnobValue::Number(value)) => {
            if !value.is_finite() || value < *lo || value > *hi {
                return Err(GenomeError::NumberOutOfBounds {
                    knob: knob_index,
                    value,
                    lo: *lo,
                    hi: *hi,
                });
            }
            let Expr::Number {
                value: target,
                is_float,
                ..
            } = node
            else {
                unreachable!("validated numeric knob")
            };
            *target = value;
            *is_float = *is_float || value.fract() != 0.0;
        }
        (Knob::Seed { .. }, KnobValue::Seed(value)) => {
            let Expr::Number {
                value: target,
                is_float,
                unit,
            } = node
            else {
                unreachable!("validated seed knob")
            };
            *target = value as f64;
            *is_float = false;
            unit.clear();
        }
        (Knob::TransformSwap { pool, .. }, KnobValue::PatternTransform(value)) => {
            if !pool.contains(&value) {
                return Err(GenomeError::TransformOutsidePool {
                    knob: knob_index,
                    name: value,
                });
            }
            match node {
                Expr::Call { func, .. } => *func = value,
                Expr::Identifier { name, .. } => *name = value,
                _ => unreachable!("validated transform-swap knob"),
            }
        }
        (Knob::Reorder { .. }, KnobValue::Order(order)) => reorder(node, &order, knob_index)?,
        (expected, actual) => {
            return Err(GenomeError::WrongValue {
                knob: knob_index,
                expected: knob_value_name(expected),
                actual: knob_value_form(&actual),
            });
        }
    }
    Ok(())
}

fn reorder(node: &mut Expr, order: &[usize], knob: usize) -> Result<(), GenomeError> {
    match node {
        Expr::Compose { left, right } => {
            validate_permutation(order, 2, knob)?;
            if order == [1, 0] {
                std::mem::swap(left, right);
            }
        }
        Expr::Pipe { .. } => {
            let mut transforms = Vec::new();
            let source = flatten_pipe(node, &mut transforms);
            validate_permutation(order, transforms.len(), knob)?;
            let reordered = order.iter().map(|index| transforms[*index].clone());
            *node = reordered.fold(source, |left, right| Expr::Pipe {
                span: neume_dsl::Span::default(),
                left: Box::new(left),
                right: Box::new(right),
            });
        }
        Expr::Call { func, args, .. } if func == "compose" => {
            validate_permutation(order, args.len(), knob)?;
            let old = args.clone();
            *args = order.iter().map(|index| old[*index].clone()).collect();
        }
        _ => unreachable!("validated reorder knob"),
    }
    Ok(())
}

fn flatten_pipe(expression: &Expr, transforms: &mut Vec<Expr>) -> Expr {
    if let Expr::Pipe { left, right, .. } = expression {
        let source = flatten_pipe(left, transforms);
        transforms.push((**right).clone());
        source
    } else {
        expression.clone()
    }
}

fn validate_permutation(order: &[usize], size: usize, knob: usize) -> Result<(), GenomeError> {
    let values = order.iter().copied().collect::<BTreeSet<_>>();
    if order.len() != size || values.len() != size || values.iter().copied().ne(0..size) {
        return Err(GenomeError::InvalidPermutation {
            knob,
            size,
            order: order.to_vec(),
        });
    }
    Ok(())
}

/// Return an immutable node at a path.
#[must_use]
pub fn at_path<'a>(expression: &'a Expr, path: &[usize]) -> Option<&'a Expr> {
    let mut node = expression;
    for &index in path {
        node = child(node, index)?;
    }
    Some(node)
}

pub(crate) fn all_paths(expression: &Expr) -> Vec<ExprPath> {
    fn visit(expression: &Expr, path: &mut ExprPath, paths: &mut Vec<ExprPath>) {
        paths.push(path.clone());
        let mut index = 0;
        while let Some(next) = child(expression, index) {
            path.push(index);
            visit(next, path, paths);
            path.pop();
            index += 1;
        }
    }

    let mut paths = Vec::new();
    visit(expression, &mut Vec::new(), &mut paths);
    paths
}

fn at_path_mut<'a>(expression: &'a mut Expr, path: &[usize]) -> Option<&'a mut Expr> {
    if let Some((&first, rest)) = path.split_first() {
        at_path_mut(child_mut(expression, first)?, rest)
    } else {
        Some(expression)
    }
}

fn child(expression: &Expr, index: usize) -> Option<&Expr> {
    match expression {
        Expr::Invoke { callee, args, .. } => {
            if index == 0 {
                Some(callee)
            } else {
                args.get(index - 1)
            }
        }
        Expr::Variant { payload, .. } => {
            if index == 0 {
                payload.as_deref()
            } else {
                None
            }
        }
        Expr::Pipe { left, right, .. }
        | Expr::Compose { left, right }
        | Expr::Stack { left, right }
        | Expr::BinOp { left, right, .. } => [left.as_ref(), right.as_ref()].get(index).copied(),
        Expr::Unary { operand, .. } => (index == 0).then_some(operand),
        Expr::Call { args, kwargs, .. } => args.get(index).or_else(|| {
            kwargs
                .get(index.saturating_sub(args.len()))
                .map(|kw| &kw.value)
        }),
        Expr::FieldAccess { obj, .. } => (index == 0).then_some(obj),
        Expr::Index { obj, index: rhs } => [obj.as_ref(), rhs.as_ref()].get(index).copied(),
        Expr::ListExpr { items }
        | Expr::TupleExpr { items }
        | Expr::WeightedChoice { items, .. }
        | Expr::Arc { items, .. }
        | Expr::Perform { args: items, .. } => items.get(index),
        Expr::If {
            cond,
            then,
            otherwise,
        } => [cond.as_ref(), then.as_ref(), otherwise.as_ref()]
            .get(index)
            .copied(),
        Expr::Let { value, body, .. } | Expr::Destructure { value, body, .. } => {
            [value.as_ref(), body.as_ref()].get(index).copied()
        }
        Expr::Match { scrutinee, cases } => {
            if index == 0 {
                Some(scrutinee)
            } else {
                cases
                    .iter()
                    .map(|case| &case.body)
                    .chain(cases.iter().filter_map(|case| case.guard.as_ref()))
                    .nth(index - 1)
            }
        }
        Expr::Do { body } => body.get(index).map(do_value),
        Expr::Quote { transform, .. } => (index == 0).then_some(transform),
        Expr::At { inner, .. } => (index == 0).then_some(inner),
        Expr::WithInstance { body, .. }
        | Expr::Lambda { body, .. }
        | Expr::Branch { body, .. }
        | Expr::LoopForever { body }
        | Expr::Cycle { body }
        | Expr::Seed { body, .. } => (index == 0).then_some(body),
        Expr::Automate { from, to, span, .. } => [from.as_ref(), to.as_ref(), span.as_ref()]
            .get(index)
            .copied(),
        Expr::RecordExpr { fields, .. } => fields.get(index).map(|field| &field.value),
        Expr::Hole { .. }
        | Expr::PitchAtom { .. }
        | Expr::Number { .. }
        | Expr::Fraction { .. }
        | Expr::Symbol { .. }
        | Expr::MiniString { .. }
        | Expr::StringLit { .. }
        | Expr::Identifier { .. }
        | Expr::QualifiedIdent { .. }
        | Expr::Solve { .. }
        | Expr::SolveChain { .. }
        | Expr::GisWalk { .. }
        | Expr::Commit { .. } => None,
    }
}

fn child_mut(expression: &mut Expr, index: usize) -> Option<&mut Expr> {
    match expression {
        Expr::Invoke { callee, args, .. } => {
            if index == 0 {
                Some(callee)
            } else {
                args.get_mut(index - 1)
            }
        }
        Expr::Variant { payload, .. } => {
            if index == 0 {
                payload.as_deref_mut()
            } else {
                None
            }
        }
        Expr::Pipe { left, right, .. }
        | Expr::Compose { left, right }
        | Expr::Stack { left, right }
        | Expr::BinOp { left, right, .. } => match index {
            0 => Some(left),
            1 => Some(right),
            _ => None,
        },
        Expr::Unary { operand, .. } => (index == 0).then_some(operand),
        Expr::Call { args, kwargs, .. } => {
            if index < args.len() {
                args.get_mut(index)
            } else {
                kwargs.get_mut(index - args.len()).map(|kw| &mut kw.value)
            }
        }
        Expr::FieldAccess { obj, .. } => (index == 0).then_some(obj),
        Expr::Index { obj, index: rhs } => match index {
            0 => Some(obj),
            1 => Some(rhs),
            _ => None,
        },
        Expr::ListExpr { items }
        | Expr::TupleExpr { items }
        | Expr::WeightedChoice { items, .. }
        | Expr::Arc { items, .. }
        | Expr::Perform { args: items, .. } => items.get_mut(index),
        Expr::If {
            cond,
            then,
            otherwise,
        } => match index {
            0 => Some(cond),
            1 => Some(then),
            2 => Some(otherwise),
            _ => None,
        },
        Expr::Let { value, body, .. } | Expr::Destructure { value, body, .. } => match index {
            0 => Some(value),
            1 => Some(body),
            _ => None,
        },
        Expr::Match { scrutinee, cases } => {
            if index == 0 {
                Some(scrutinee)
            } else {
                let count = cases.len();
                if index <= count {
                    cases.get_mut(index - 1).map(|case| &mut case.body)
                } else {
                    cases
                        .iter_mut()
                        .filter_map(|case| case.guard.as_mut())
                        .nth(index - count - 1)
                }
            }
        }
        Expr::Do { body } => body.get_mut(index).map(do_value_mut),
        Expr::Quote { transform, .. } => (index == 0).then_some(transform),
        Expr::At { inner, .. } => (index == 0).then_some(inner),
        Expr::WithInstance { body, .. }
        | Expr::Lambda { body, .. }
        | Expr::Branch { body, .. }
        | Expr::LoopForever { body }
        | Expr::Cycle { body }
        | Expr::Seed { body, .. } => (index == 0).then_some(body),
        Expr::Automate { from, to, span, .. } => match index {
            0 => Some(from),
            1 => Some(to),
            2 => Some(span),
            _ => None,
        },
        Expr::RecordExpr { fields, .. } => fields.get_mut(index).map(|field| &mut field.value),
        Expr::Hole { .. }
        | Expr::PitchAtom { .. }
        | Expr::Number { .. }
        | Expr::Fraction { .. }
        | Expr::Symbol { .. }
        | Expr::MiniString { .. }
        | Expr::StringLit { .. }
        | Expr::Identifier { .. }
        | Expr::QualifiedIdent { .. }
        | Expr::Solve { .. }
        | Expr::SolveChain { .. }
        | Expr::GisWalk { .. }
        | Expr::Commit { .. } => None,
    }
}

const fn do_value(statement: &DoStmt) -> &Expr {
    match statement {
        DoStmt::Let { value, .. } | DoStmt::Yield { value } | DoStmt::Expr { value } => value,
    }
}

fn do_value_mut(statement: &mut DoStmt) -> &mut Expr {
    match statement {
        DoStmt::Let { value, .. } | DoStmt::Yield { value } | DoStmt::Expr { value } => value,
    }
}

const fn knob_value_name(knob: &Knob) -> &'static str {
    match knob {
        Knob::NumArg { .. } => "number",
        Knob::Seed { .. } => "seed",
        Knob::TransformSwap { .. } => "transform",
        Knob::Reorder { .. } => "order",
    }
}

const fn knob_value_form(value: &KnobValue) -> &'static str {
    match value {
        KnobValue::Number(_) => "number",
        KnobValue::Seed(_) => "seed",
        KnobValue::PatternTransform(_) => "transform",
        KnobValue::Order(_) => "order",
    }
}

const fn form_name(expression: &Expr) -> &'static str {
    match expression {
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
        Expr::StringLit { .. } => "string",
        Expr::Identifier { .. } => "identifier",
        Expr::Pipe { .. } => "pipe",
        Expr::Compose { .. } => "compose",
        Expr::Stack { .. } => "stack",
        Expr::BinOp { .. } => "binary operation",
        Expr::Unary { .. } => "unary operation",
        Expr::Call { .. } => "call",
        Expr::FieldAccess { .. } => "field access",
        Expr::Index { .. } => "index",
        Expr::ListExpr { .. } => "list",
        Expr::TupleExpr { .. } => "tuple",
        Expr::QualifiedIdent { .. } => "qualified identifier",
        Expr::If { .. } => "if",
        Expr::Let { .. } => "let",
        Expr::Match { .. } => "match",
        Expr::Hole { .. } => "hole",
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
        Expr::WeightedChoice { .. } => "weighted choice",
        Expr::Seed { .. } => "seed expression",
        Expr::RecordExpr { .. } => "record",
        Expr::Solve { .. } => "solve",
        Expr::SolveChain { .. } => "solve chain",
        Expr::GisWalk { .. } => "GIS walk",
    }
}

/// Invalid genome or substitution.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum GenomeError {
    /// A path does not address an expression node.
    #[error("knob {knob} has invalid expression path {path:?}")]
    InvalidPath {
        /// Knob index.
        knob: usize,
        /// Invalid path.
        path: ExprPath,
    },
    /// Two knobs address one locus ambiguously.
    #[error("multiple knobs address expression path {path:?}")]
    DuplicatePath {
        /// Duplicated path.
        path: ExprPath,
    },
    /// Numeric bounds are non-finite or reversed.
    #[error("knob {knob} has invalid numeric bounds [{lo}, {hi}]")]
    InvalidBounds {
        /// Knob index.
        knob: usize,
        /// Lower bound.
        lo: f64,
        /// Upper bound.
        hi: f64,
    },
    /// A knob targets the wrong expression form.
    #[error("knob {knob} expected {expected}, found {actual}")]
    WrongNode {
        /// Knob index.
        knob: usize,
        /// Required form.
        expected: &'static str,
        /// Actual form.
        actual: &'static str,
    },
    /// A transform pool has no choices.
    #[error("transform-swap knob {knob} has an empty pool")]
    EmptyTransformPool {
        /// Knob index.
        knob: usize,
    },
    /// A transform pool contains an empty name.
    #[error("transform-swap knob {knob} contains an empty transform name")]
    EmptyTransformName {
        /// Knob index.
        knob: usize,
    },
    /// A transform name is absent from the supplied registry.
    #[error("transform-swap knob {knob} names unregistered transform `{name}`")]
    UnknownTransform {
        /// Knob index.
        knob: usize,
        /// Unknown name.
        name: String,
    },
    /// Substitution names a missing knob.
    #[error("genome has no knob {knob}")]
    UnknownKnob {
        /// Missing index.
        knob: usize,
    },
    /// Substitution count differs from knob count.
    #[error("genome expected {expected} knob values, received {actual}")]
    ValueCount {
        /// Knob count.
        expected: usize,
        /// Value count.
        actual: usize,
    },
    /// Numeric substitution is outside its declared interval.
    #[error("knob {knob} value {value} is outside [{lo}, {hi}]")]
    NumberOutOfBounds {
        /// Knob index.
        knob: usize,
        /// Proposed value.
        value: f64,
        /// Lower bound.
        lo: f64,
        /// Upper bound.
        hi: f64,
    },
    /// PatternTransform substitution is not in the declared pool.
    #[error("knob {knob} cannot select transform `{name}` outside its pool")]
    TransformOutsidePool {
        /// Knob index.
        knob: usize,
        /// Proposed name.
        name: String,
    },
    /// Reordering did not provide a complete permutation.
    #[error("knob {knob} expected a permutation of 0..{size}, received {order:?}")]
    InvalidPermutation {
        /// Knob index.
        knob: usize,
        /// Number of children.
        size: usize,
        /// Invalid order.
        order: Vec<usize>,
    },
    /// Substitution value kind disagrees with the knob.
    #[error("knob {knob} expected {expected} value, received {actual}")]
    WrongValue {
        /// Knob index.
        knob: usize,
        /// Expected kind.
        expected: &'static str,
        /// Actual kind.
        actual: &'static str,
    },
}

#[cfg(test)]
mod tests {
    use neume_dsl::{Expr, Span};
    use neume_pattern_transform::default_registry;

    use super::*;

    fn number(value: f64) -> Expr {
        Expr::Number {
            value,
            is_float: value.fract() != 0.0,
            unit: String::new(),
        }
    }

    fn call(name: &str, args: Vec<Expr>) -> Expr {
        Expr::Call {
            span: Span::default(),
            func: name.to_owned(),
            args,
            kwargs: Vec::new(),
        }
    }

    fn base() -> Expr {
        Expr::Call {
            span: Span::default(),
            func: "compose".into(),
            args: vec![
                call("transpose", vec![number(0.0)]),
                call("humanize", vec![number(4.0), number(6.0), number(9.0)]),
            ],
            kwargs: Vec::new(),
        }
    }

    #[test]
    fn numeric_argument_substitution_uses_fixed_path() {
        let genome = Genome::new(
            base(),
            vec![Knob::NumArg {
                path: vec![0, 0],
                lo: -12.0,
                hi: 12.0,
            }],
        )
        .unwrap();
        let changed = genome.substitute(0, KnobValue::Number(7.0)).unwrap();
        assert!(matches!(
            at_path(&changed, &[0, 0]),
            Some(Expr::Number { value: 7.0, .. })
        ));
    }

    #[test]
    fn seed_substitution_uses_fixed_path() {
        let genome = Genome::new(base(), vec![Knob::Seed { path: vec![1, 2] }]).unwrap();
        let changed = genome.substitute(0, KnobValue::Seed(42)).unwrap();
        assert!(matches!(
            at_path(&changed, &[1, 2]),
            Some(Expr::Number {
                value: 42.0,
                is_float: false,
                ..
            })
        ));
    }

    #[test]
    fn transform_swap_uses_registry_and_fixed_path() {
        let genome = Genome::new(
            base(),
            vec![Knob::TransformSwap {
                path: vec![0],
                pool: vec!["transpose".into(), "octave".into()],
            }],
        )
        .unwrap();
        genome.validate_transforms(&default_registry()).unwrap();
        let changed = genome
            .substitute(0, KnobValue::PatternTransform("octave".into()))
            .unwrap();
        assert!(matches!(
            at_path(&changed, &[0]),
            Some(Expr::Call { func, .. }) if func == "octave"
        ));
    }

    #[test]
    fn reorder_substitution_permutates_compose_members() {
        let genome = Genome::new(base(), vec![Knob::Reorder { path: Vec::new() }]).unwrap();
        let changed = genome.substitute(0, KnobValue::Order(vec![1, 0])).unwrap();
        let Expr::Call { args, .. } = changed else {
            panic!("expected compose call");
        };
        assert!(matches!(&args[0], Expr::Call { func, .. } if func == "humanize"));
        assert!(matches!(&args[1], Expr::Call { func, .. } if func == "transpose"));
    }

    #[test]
    fn reorder_substitution_preserves_pipe_source() {
        let source = Expr::MiniString {
            source: "60 64".into(),
        };
        let pipe = Expr::Pipe {
            span: Span::default(),
            left: Box::new(Expr::Pipe {
                span: Span::default(),
                left: Box::new(source.clone()),
                right: Box::new(call("transpose", vec![number(7.0)])),
            }),
            right: Box::new(call("humanize", vec![number(4.0)])),
        };
        let genome = Genome::new(pipe, vec![Knob::Reorder { path: Vec::new() }]).unwrap();
        let changed = genome.substitute(0, KnobValue::Order(vec![1, 0])).unwrap();
        let Expr::Pipe { left, right, .. } = changed else {
            panic!("expected outer pipe");
        };
        assert!(matches!(*right, Expr::Call { func, .. } if func == "transpose"));
        let Expr::Pipe {
            left: preserved,
            right: first,
            ..
        } = *left
        else {
            panic!("expected inner pipe");
        };
        assert_eq!(*preserved, source);
        assert!(matches!(*first, Expr::Call { func, .. } if func == "humanize"));
    }
}
