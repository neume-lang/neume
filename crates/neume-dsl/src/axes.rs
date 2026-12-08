//! Elaboration of finite axes, maps and indexed families.

use neume_package::PackageValue;
use neume_structure::{FiniteAxis, FiniteError, IndexMap};

use super::{
    CompileDiagnostic, Compiler, CoreExpr, CoreForm, DslType, Expr, FiniteOp, Span, Stmt, TypeExpr,
    merged_effects, types_compatible,
};

impl Compiler<'_> {
    pub(super) fn declare_axes(
        &mut self,
        program: &crate::Program,
        diagnostics: &mut Vec<CompileDiagnostic>,
    ) {
        if self.exposed.contains_key("axis")
            || program
                .statements
                .iter()
                .any(|stmt| matches!(stmt, Stmt::ValueDecl { name, .. } if name == "axis"))
        {
            return;
        }
        for stmt in &program.statements {
            let Stmt::ValueDecl {
                span,
                name,
                params,
                value: Expr::Call {
                    func, args, kwargs, ..
                },
            } = stmt
            else {
                continue;
            };
            if func != "axis" || !params.is_empty() {
                continue;
            }
            let labels = args
                .iter()
                .map(|arg| match arg {
                    Expr::Symbol { name } => Ok(name.clone()),
                    _ => Err(error("dsl.axis-label", *span, "axis labels use :name")),
                })
                .collect::<Result<Vec<_>, _>>();
            let axis = labels.and_then(|labels| {
                if !kwargs.is_empty() {
                    return Err(error(
                        "dsl.axis-label",
                        *span,
                        "write Name = axis(:first, :second)",
                    ));
                }
                FiniteAxis::new(name.clone(), labels).map_err(|cause| finite_error(*span, &cause))
            });
            match axis {
                Ok(axis) if !self.axes.contains_key(name) => {
                    self.axes.insert(name.clone(), axis);
                }
                Ok(_) => diagnostics.push(error(
                    "dsl.duplicate-axis",
                    *span,
                    format!("axis `{name}` is already declared"),
                )),
                Err(cause) => diagnostics.push(cause),
            }
        }
    }

    pub(super) fn axis_definition(
        &mut self,
        name: &str,
        params: &[crate::ValueParam],
        value: &Expr,
        span: Span,
    ) -> Option<CoreExpr> {
        if self.scope.is_some()
            || !params.is_empty()
            || !matches!(value, Expr::Call { func, .. } if func == "axis")
        {
            return None;
        }
        let axis = self.axes.get(name)?.clone();
        let labels = axis
            .labels()
            .iter()
            .cloned()
            .map(PackageValue::Text)
            .collect();
        Some(self.literal(
            span,
            DslType::Axis(Box::new(axis)),
            PackageValue::List(labels),
        ))
    }

    pub(super) fn resolve_finite_type(
        &self,
        name: &str,
        arguments: &[TypeExpr],
        span: Span,
    ) -> Option<Result<DslType, CompileDiagnostic>> {
        Some(match (name, arguments) {
            ("Axis", [axis]) => self.named_axis(axis).map(DslType::Axis),
            ("Index", [axis]) => self.named_axis(axis).map(DslType::Index),
            ("IndexMap", [source, target]) => (|| {
                Ok(DslType::IndexMap {
                    source: self.named_axis(source)?,
                    target: self.named_axis(target)?,
                })
            })(),
            ("Family", [axis, item]) => (|| {
                Ok(DslType::Family {
                    axis: self.named_axis(axis)?,
                    item: Box::new(self.resolve_type(item)?),
                })
            })(),
            ("FamilyBy", [axis, slots]) => self.resolve_dependent_family(axis, slots, span),
            ("Axis" | "Index" | "IndexMap" | "Family" | "FamilyBy", _) => Err(error(
                "dsl.type-arity",
                span,
                format!("wrong number of type arguments for `{name}`"),
            )),
            _ => return None,
        })
    }

    fn named_axis(&self, source: &TypeExpr) -> Result<Box<FiniteAxis>, CompileDiagnostic> {
        let name = source.path.join(".");
        if source.arguments.is_empty()
            && source.row.is_none()
            && source.variant.is_none()
            && let Some(axis) = self.axes.get(&name)
        {
            return Ok(Box::new(axis.clone()));
        }
        Err(error(
            "dsl.unknown-axis",
            source.span,
            format!("`{name}` is not a declared axis"),
        ))
    }

    fn resolve_dependent_family(
        &self,
        axis: &TypeExpr,
        slots: &TypeExpr,
        span: Span,
    ) -> Result<DslType, CompileDiagnostic> {
        let axis = self.named_axis(axis)?;
        let DslType::Record(slots) = self.resolve_type(slots)? else {
            return Err(error(
                "dsl.family-slots",
                span,
                "FamilyBy needs a closed record of entry types",
            ));
        };
        axis.check_arity(slots.len())
            .map_err(|cause| finite_error(span, &cause))?;
        for label in slots.keys() {
            axis.offset(label)
                .map_err(|cause| finite_error(span, &cause))?;
        }
        Ok(DslType::FamilyBy { axis, slots })
    }

    pub(super) fn compile_index_lookup(
        &mut self,
        obj: &Expr,
        index: &Expr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let table = self.compile_expr(obj, span)?;
        let axis = match &table.ty {
            DslType::Family { axis, .. }
            | DslType::FamilyBy { axis, .. }
            | DslType::IndexMap { source: axis, .. } => axis,
            ty => {
                return Err(error(
                    "dsl.not-indexed",
                    span,
                    format!("`{ty}` is not a family or index map"),
                ));
            }
        };
        let index = self.compile_expected(index, span, Some(&DslType::Index(axis.clone())))?;
        ensure_axis_index(axis, &index, span)?;
        let result = match &table.ty {
            DslType::Family { item, .. } => (**item).clone(),
            DslType::FamilyBy { slots, .. } => {
                let offset = known_offset(axis, &index, span)?;
                slots[&axis.labels()[offset]].clone()
            }
            DslType::IndexMap { target, .. } => DslType::Index(target.clone()),
            _ => unreachable!("checked indexed type"),
        };
        self.finite_node(FiniteOp::Lookup, vec![table, index], result, span)
    }

    pub(super) fn compile_finite_call(
        &mut self,
        name: &str,
        args: &[Expr],
        kwargs: &[crate::KwArg],
        expected: Option<&DslType>,
        span: Span,
    ) -> Option<Result<CoreExpr, CompileDiagnostic>> {
        let compile = match name {
            "axis" => {
                return Some(Err(error(
                    "dsl.axis-declaration",
                    span,
                    "declare an axis with a top-level definition such as Pulse = axis(:one, :two)",
                )));
            }
            "index" => {
                return Some(
                    if let [axis, Expr::Symbol { name }] = args
                        && kwargs.is_empty()
                    {
                        (|| {
                            let domain = self.compile_expr(axis, span)?;
                            self.compile_axis_label(axis_value(&domain, span)?, name, span)
                        })()
                    } else {
                        Err(call_syntax(span, "index(Axis, :label)"))
                    },
                );
            }
            "family" => {
                return Some(
                    if let Some((axis, entries)) = args.split_first().filter(|_| kwargs.is_empty())
                    {
                        self.compile_family(axis, entries, expected, span)
                    } else {
                        Err(call_syntax(span, "family(Axis, entry, ...)"))
                    },
                );
            }
            "index_map" => {
                return Some(
                    if let [source, target, entries @ ..] = args
                        && kwargs.is_empty()
                    {
                        self.compile_index_map(source, target, entries, span)
                    } else {
                        Err(call_syntax(span, "index_map(Source, Target, :image, ...)"))
                    },
                );
            }
            "reindex" => (FiniteOp::Reindex, 2, "reindex(family, map)"),
            "compose_maps" => (FiniteOp::ComposeMaps, 2, "compose_maps(first, second)"),
            "tabulate" => {
                return Some(
                    if let [axis, callback] = args
                        && kwargs.is_empty()
                    {
                        self.compile_tabulate(axis, callback, expected, span)
                    } else {
                        Err(call_syntax(span, "tabulate(Axis, function)"))
                    },
                );
            }
            "ordinal" => (FiniteOp::Ordinal, 1, "ordinal(index)"),
            "degree_grid" => (FiniteOp::DegreeGrid, 1, "degree_grid(family)"),
            _ => return None,
        };
        Some((|| {
            let (operation, arity, syntax) = compile;
            if !kwargs.is_empty() || args.len() != arity {
                return Err(call_syntax(span, syntax));
            }
            let arguments = args
                .iter()
                .map(|arg| self.compile_expr(arg, span))
                .collect::<Result<Vec<_>, _>>()?;
            let result = finite_result(operation, &arguments, span)?;
            self.finite_node(operation, arguments, result, span)
        })())
    }

    fn compile_family(
        &mut self,
        domain: &Expr,
        entries: &[Expr],
        expected: Option<&DslType>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let domain = self.compile_expr(domain, span)?;
        let axis = Box::new(axis_value(&domain, span)?.clone());
        axis.check_arity(entries.len())
            .map_err(|cause| finite_error(span, &cause))?;
        let slots = match expected {
            Some(DslType::FamilyBy {
                axis: declared,
                slots,
            }) if *declared == axis => Some(slots),
            _ => None,
        };
        let mut item = match expected {
            Some(DslType::Family {
                axis: declared,
                item,
            }) if *declared == axis => Some((**item).clone()),
            _ => None,
        };
        let mut values = Vec::new();
        for (label, entry) in axis.labels().iter().zip(entries) {
            let expected = slots.map_or(item.as_ref(), |types| types.get(label));
            let term = self.compile_expected(entry, span, expected)?;
            if let Some(ty) = expected
                && !types_compatible(ty, &term.ty)
            {
                return Err(error(
                    "dsl.family-entry-type",
                    term.span,
                    format!(
                        "entry `:{label}` of `{}` needs `{ty}`, found `{}`",
                        axis.name(),
                        term.ty
                    ),
                ));
            }
            item.get_or_insert_with(|| term.ty.clone());
            values.push(term);
        }
        let ty = if let Some(slots) = slots {
            DslType::FamilyBy {
                axis,
                slots: slots.clone(),
            }
        } else {
            DslType::Family {
                axis,
                item: Box::new(item.expect("nonempty validated axis")),
            }
        };
        self.finite_node(FiniteOp::Family, values, ty, span)
    }

    fn compile_index_map(
        &mut self,
        source: &Expr,
        target: &Expr,
        entries: &[Expr],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let source_term = self.compile_expr(source, span)?;
        let target_term = self.compile_expr(target, span)?;
        let source = axis_value(&source_term, span)?;
        let target = axis_value(&target_term, span)?;
        source
            .check_arity(entries.len())
            .map_err(|cause| finite_error(span, &cause))?;
        let expected = DslType::Index(Box::new(target.clone()));
        let images = entries
            .iter()
            .map(|entry| {
                if let Expr::Symbol { name } = entry {
                    return self.compile_axis_label(target, name, span);
                }
                let index = self.compile_expected(entry, span, Some(&expected))?;
                ensure_axis_index(target, &index, span)?;
                Ok(index)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let ty = DslType::IndexMap {
            source: Box::new(source.clone()),
            target: Box::new(target.clone()),
        };
        let mut arguments = vec![source_term, target_term];
        arguments.extend(images);
        self.finite_node(FiniteOp::Map, arguments, ty, span)
    }

    pub(super) fn compile_axis_label(
        &mut self,
        axis: &FiniteAxis,
        name: &str,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let offset = axis
            .offset(name)
            .map_err(|cause| finite_error(span, &cause))?;
        Ok(self.literal(
            span,
            DslType::Index(Box::new(axis.clone())),
            PackageValue::Integer(offset as i64),
        ))
    }

    fn compile_tabulate(
        &mut self,
        domain: &Expr,
        callback: &Expr,
        desired: Option<&DslType>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let domain = self.compile_expr(domain, span)?;
        let axis = Box::new(axis_value(&domain, span)?.clone());
        let index = DslType::Index(axis.clone());
        let result = match desired {
            Some(DslType::Family {
                axis: declared,
                item,
            }) if *declared == axis => item.clone(),
            _ => Box::new(DslType::Unknown),
        };
        let expected = DslType::Function {
            parameters: vec![index.clone()],
            result,
            row: super::EffectRow::default(),
        };
        let callback = self.compile_expected(callback, span, Some(&expected))?;
        let DslType::Function {
            parameters,
            result,
            row,
        } = &callback.ty
        else {
            return Err(error(
                "dsl.tabulate-function",
                span,
                format!("tabulate needs a function of type Function[{index}, Result]"),
            ));
        };
        if !row.is_empty() {
            return Err(error(
                "dsl.tabulate-effect",
                span,
                "tabulate needs a callback with no pending effect requests",
            ));
        }
        if parameters != &[index] {
            return Err(error(
                "dsl.tabulate-function",
                span,
                format!(
                    "tabulate function must take one index from `{}`",
                    axis.name()
                ),
            ));
        }
        let ty = DslType::Family {
            axis,
            item: result.clone(),
        };
        self.finite_node(FiniteOp::Tabulate, vec![domain, callback], ty, span)
    }

    fn finite_node(
        &mut self,
        operation: FiniteOp,
        arguments: Vec<CoreExpr>,
        ty: DslType,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let effects = merged_effects(&arguments);
        let form = CoreForm::Finite {
            operation,
            arguments,
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, value))
    }
}

fn finite_result(
    operation: FiniteOp,
    args: &[CoreExpr],
    span: Span,
) -> Result<DslType, CompileDiagnostic> {
    use DslType::{Family, FamilyBy, Index, IndexMap};
    match (operation, args) {
        (FiniteOp::Reindex, [family, map]) => {
            let IndexMap { source, target } = &map.ty else {
                return Err(error(
                    "dsl.expected-index-map",
                    span,
                    "reindex needs an index map as its second input",
                ));
            };
            match &family.ty {
                Family { axis, item } if axis == target => Ok(Family {
                    axis: source.clone(),
                    item: item.clone(),
                }),
                FamilyBy { axis, slots } if axis == target => {
                    let Some(PackageValue::List(offsets)) = &map.value else {
                        return Err(error(
                            "dsl.family-index-static",
                            span,
                            "reindexing a FamilyBy needs a known map to determine the entry types",
                        ));
                    };
                    let mapping = checked_map(source, target, offsets, span)?;
                    let slots = source
                        .labels()
                        .iter()
                        .zip(mapping.offsets())
                        .map(|(label, &image)| {
                            (label.clone(), slots[&target.labels()[image]].clone())
                        })
                        .collect();
                    Ok(FamilyBy {
                        axis: source.clone(),
                        slots,
                    })
                }
                Family { axis, .. } | FamilyBy { axis, .. } => Err(error(
                    "dsl.index-axis",
                    span,
                    format!(
                        "map targets `{}`, family is indexed by `{}`",
                        target.name(),
                        axis.name()
                    ),
                )),
                _ => Err(error(
                    "dsl.expected-family",
                    span,
                    "reindex needs a family as its first input",
                )),
            }
        }
        (FiniteOp::ComposeMaps, [first, second]) => match (&first.ty, &second.ty) {
            (
                IndexMap {
                    source,
                    target: middle,
                },
                IndexMap {
                    source: next,
                    target,
                },
            ) if middle == next => Ok(IndexMap {
                source: source.clone(),
                target: target.clone(),
            }),
            (IndexMap { target, .. }, IndexMap { source, .. }) => Err(error(
                "dsl.index-axis",
                span,
                format!(
                    "first map targets `{}`, second map starts at `{}`",
                    target.name(),
                    source.name()
                ),
            )),
            _ => Err(error(
                "dsl.expected-index-map",
                span,
                "compose_maps takes two index maps",
            )),
        },
        (FiniteOp::Ordinal, [index]) if matches!(index.ty, Index(_)) => Ok(DslType::Integer),
        (FiniteOp::Ordinal, [_]) => Err(error(
            "dsl.expected-index",
            span,
            "ordinal takes a nominal axis index",
        )),
        (FiniteOp::DegreeGrid, [family]) => match &family.ty {
            Family { item, .. } if **item == DslType::Integer => Ok(DslType::Pattern),
            _ => Err(error(
                "dsl.degree-grid-type",
                span,
                "degree_grid needs a family of Integer degrees, with 0 for a rest",
            )),
        },
        _ => unreachable!("checked finite operation arity"),
    }
}

pub(super) fn checked_map<'a>(
    source: &'a FiniteAxis,
    target: &'a FiniteAxis,
    values: &[PackageValue],
    span: Span,
) -> Result<IndexMap<'a>, CompileDiagnostic> {
    let offsets = values
        .iter()
        .map(|value| {
            if let PackageValue::Integer(offset) = value
                && let Ok(offset) = usize::try_from(*offset)
            {
                Ok(offset)
            } else {
                Err(error(
                    "dsl.index-offset",
                    span,
                    "index-map image is not a valid offset",
                ))
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    IndexMap::new(source, target, offsets).map_err(|cause| finite_error(span, &cause))
}

fn axis_value(expr: &CoreExpr, span: Span) -> Result<&FiniteAxis, CompileDiagnostic> {
    if let DslType::Axis(axis) = &expr.ty {
        Ok(axis)
    } else {
        Err(error(
            "dsl.expected-axis",
            span,
            format!("expected a declared axis, found `{}`", expr.ty),
        ))
    }
}

fn ensure_axis_index(
    axis: &FiniteAxis,
    index: &CoreExpr,
    span: Span,
) -> Result<(), CompileDiagnostic> {
    if matches!(&index.ty, DslType::Index(found) if **found == *axis) {
        Ok(())
    } else {
        Err(error(
            "dsl.index-axis",
            span,
            format!("expected Index[{}], found `{}`", axis.name(), index.ty),
        ))
    }
}

fn known_offset(
    axis: &FiniteAxis,
    index: &CoreExpr,
    span: Span,
) -> Result<usize, CompileDiagnostic> {
    if let Some(PackageValue::Integer(offset)) = &index.value
        && let Ok(offset) = usize::try_from(*offset)
    {
        axis.check_offset(offset)
            .map_err(|cause| finite_error(span, &cause))?;
        Ok(offset)
    } else {
        Err(error(
            "dsl.family-index-static",
            span,
            "this entry needs a statically known index",
        ))
    }
}

pub(super) fn finite_error(span: Span, cause: &FiniteError) -> CompileDiagnostic {
    error("dsl.finite-axis", span, cause.to_string())
}

fn call_syntax(span: Span, syntax: &str) -> CompileDiagnostic {
    error("dsl.finite-call", span, format!("write {syntax}"))
}

fn error(code: &str, span: Span, message: impl Into<String>) -> CompileDiagnostic {
    CompileDiagnostic::new(code, span, message)
}
