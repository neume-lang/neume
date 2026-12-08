//! Type checking for local bindings, cases and score pattern values.

use super::{
    Binding, CompileDiagnostic, Compiler, CoreCase, CoreExpr, CoreForm, DslType, Expr, Span,
    local_origin, merged_effects, record_fields, types_compatible,
};
use crate::MatchPattern;
use neume_package::PackageValue;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn score_transform_type() -> DslType {
    DslType::Transform {
        source: Box::new(DslType::Pattern),
        target: Box::new(DslType::Pattern),
    }
}

pub(super) fn is_score_transform(ty: &DslType) -> bool {
    matches!(ty, DslType::Transform { source, target } if **source == DslType::Pattern && **target == DslType::Pattern)
}

pub(crate) fn score_use_name(expr: &Expr) -> String {
    format!("$score.{}", crate::unparse::unparse_expr(expr))
}

impl Compiler<'_> {
    pub(super) fn compile_if(
        &mut self,
        cond: &Expr,
        yes: &Expr,
        no: &Expr,
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let condition = self.compile_expected(cond, span, Some(&DslType::Bool))?;
        if condition.ty != DslType::Bool
            || condition.effects.iter().any(|effect| {
                !matches!(
                    effect,
                    super::EffectClass::Pure
                        | super::EffectClass::Operation(_)
                        | super::EffectClass::MaskedOperation { .. }
                        | super::EffectClass::RowTail { .. }
                )
            })
        {
            return Err(error(
                "dsl.conditional-type",
                condition.span,
                "if needs a Bool condition evaluated during score preparation",
            ));
        }
        let then = self.compile_expected(yes, span, expected)?;
        let ty = expected.unwrap_or(&then.ty).clone();
        let otherwise = self.compile_expected(no, span, Some(&ty))?;
        if !types_compatible(&ty, &then.ty) || !types_compatible(&ty, &otherwise.ty) {
            return Err(error(
                "dsl.conditional-type",
                span,
                format!(
                    "if branches must agree, found `{}` and `{}`",
                    then.ty, otherwise.ty
                ),
            ));
        }
        let effects = merged_effects([&condition, &then, &otherwise]);
        let name = "$if".to_owned();
        let guard = self.node(
            condition.span,
            DslType::Bool,
            BTreeSet::new(),
            CoreForm::Reference(local_origin(&name)),
            None,
        );
        let cases = vec![
            CoreCase {
                pat: MatchPattern::Identifier { name },
                guard: Some(guard),
                body: then,
            },
            CoreCase {
                pat: MatchPattern::Wildcard,
                guard: None,
                body: otherwise,
            },
        ];
        let form = CoreForm::Select {
            value: Box::new(condition),
            cases,
        };
        let reduced = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, reduced))
    }
    pub(super) fn compile_score_uses(
        &mut self,
        source: &Expr,
        expected: &DslType,
        span: Span,
        prepared: &mut BTreeMap<String, CoreExpr>,
    ) -> Result<(), CompileDiagnostic> {
        match source {
            Expr::Pipe { left, right, .. } => {
                self.compile_score_uses(left, &DslType::Pattern, span, prepared)?;
                self.compile_score_uses(right, &score_transform_type(), span, prepared)?;
            }
            Expr::Compose { left, right } | Expr::Stack { left, right } => {
                self.compile_score_uses(left, expected, span, prepared)?;
                self.compile_score_uses(right, expected, span, prepared)?;
            }
            Expr::Call {
                func, args, kwargs, ..
            } if func == "scan" && !self.bindings.contains_key(func) => {
                if let Some(step) = kwargs
                    .iter()
                    .find(|argument| argument.key == "step")
                    .map(|argument| &argument.value)
                    .or_else(|| args.get(1))
                {
                    self.compile_score_uses(step, &score_transform_type(), span, prepared)?;
                }
            }
            // Unqualified requests belong to the improv kernel and stay in
            // the ordinary score interpreter.
            Expr::Perform { op, .. } if !op.contains('.') => {}
            Expr::Invoke { .. }
            | Expr::Call { .. }
            | Expr::Index { .. }
            | Expr::Perform { .. }
            | Expr::WithInstance { .. } => {
                if let Expr::Call { func, .. } = source {
                    let structural = (func == "degree_grid" || super::is_lens_call(func))
                        && !self.bindings.contains_key(func)
                        && !self.exposed.contains_key(func);
                    if !matches!(func.as_str(), "handle" | "mask")
                        && !structural
                        && !self.is_score_function(func)
                    {
                        return Ok(());
                    }
                }
                if let Expr::Index { obj, .. } = source
                    && !self.is_score_index(obj)
                {
                    return Ok(());
                }
                let key = score_use_name(source);
                if let Some(term) = prepared.get(&key) {
                    return check_score_type(expected, term, span);
                }
                let term = self.compile_expected(source, span, Some(expected))?;
                check_score_type(expected, &term, span)?;
                prepared.insert(key, term);
            }
            _ => {}
        }
        Ok(())
    }

    fn is_score_function(&self, name: &str) -> bool {
        let mut path = name.rsplitn(2, '.');
        if let Some(binding) = self.bindings.get(name) {
            return matches!(binding.ty, DslType::Function { .. });
        }
        let Some((field, base)) = path.next().zip(path.next()) else {
            return false;
        };
        let Some(binding) = self.bindings.get(base) else {
            return false;
        };
        record_fields(&binding.ty)
            .and_then(|fields| fields.get(field))
            .is_some_and(|ty| matches!(ty, DslType::Function { .. }))
    }

    fn is_score_index(&self, source: &Expr) -> bool {
        if let Some(path) = super::expression_path(source) {
            return self.bindings.get(&path.join(".")).is_some_and(|binding| {
                matches!(
                    binding.ty,
                    DslType::Family { .. } | DslType::FamilyBy { .. }
                )
            });
        }
        matches!(source, Expr::Call { func, .. } if matches!(func.as_str(), "family" | "reindex" | "tabulate"))
    }
    pub(super) fn compile_bind(
        &mut self,
        pat: &MatchPattern,
        value: &Expr,
        body: &Expr,
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if !irrefutable(pat) {
            return Err(error(
                "dsl.refutable-binding",
                span,
                "use match to test a tag or literal",
            ));
        }
        let value = self.compile_expr(value, span)?;
        let names = checked_pattern(pat, &value.ty, span)?;
        let body = self.in_value_scope(names, |compiler| {
            compiler.compile_expected(body, span, expected)
        })?;
        let ty = body.ty.clone();
        let effects = merged_effects([&value, &body]);
        let form = CoreForm::Bind {
            pat: pat.clone(),
            value: Box::new(value),
            body: Box::new(body),
        };
        let reduced = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, reduced))
    }

    pub(super) fn compile_select(
        &mut self,
        value: &Expr,
        cases: &[crate::MatchCase],
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let value = self.compile_expr(value, span)?;
        check_coverage(cases, &value.ty, span)?;
        let mut result = expected.cloned();
        let mut arms = Vec::new();
        let mut covered = BTreeSet::new();
        for case in cases {
            let narrowed = match (&value.ty, &case.pat) {
                (DslType::Variant { alternatives, tail }, MatchPattern::Identifier { .. }) => {
                    Some(DslType::Variant {
                        alternatives: alternatives
                            .iter()
                            .filter(|(label, _)| !covered.contains(label.as_str()))
                            .map(|(label, ty)| (label.clone(), ty.clone()))
                            .collect(),
                        tail: tail.clone(),
                    })
                }
                _ => None,
            };
            let names = checked_pattern(&case.pat, narrowed.as_ref().unwrap_or(&value.ty), span)?;
            let (guard, body) = self.in_value_scope(names, |compiler| {
                let guard = case
                    .guard
                    .as_ref()
                    .map(|condition| {
                        let guard =
                            compiler.compile_expected(condition, span, Some(&DslType::Bool))?;
                        if guard.ty != DslType::Bool
                            || guard.effects.iter().any(|effect| {
                                !matches!(
                                    effect,
                                    super::EffectClass::Pure
                                        | super::EffectClass::Operation(_)
                                        | super::EffectClass::MaskedOperation { .. }
                                        | super::EffectClass::RowTail { .. }
                                )
                            })
                        {
                            return Err(error(
                                "dsl.case-guard",
                                guard.span,
                                "a case guard needs a Bool evaluated during score preparation",
                            ));
                        }
                        Ok(guard)
                    })
                    .transpose()?;
                let body = compiler.compile_expected(&case.body, span, result.as_ref())?;
                Ok((guard, body))
            })?;
            if let Some(ty) = &result
                && !types_compatible(ty, &body.ty)
            {
                return Err(error(
                    "dsl.case-result",
                    body.span,
                    format!("case returns `{}`, expected `{ty}`", body.ty),
                ));
            }
            result.get_or_insert_with(|| body.ty.clone());
            if let DslType::Variant { alternatives, .. } = &value.ty
                && let Some(label) = covered_label(case, alternatives)
            {
                covered.insert(label);
            }
            arms.push(CoreCase {
                pat: case.pat.clone(),
                guard,
                body,
            });
        }
        let effects = merged_effects(
            std::iter::once(&value).chain(
                arms.iter()
                    .flat_map(|arm| arm.guard.iter().chain(std::iter::once(&arm.body))),
            ),
        );
        let form = CoreForm::Select {
            value: Box::new(value),
            cases: arms,
        };
        let reduced = self.fold_form(&form, span)?;
        Ok(self.node(
            span,
            result.unwrap_or(DslType::Unknown),
            effects,
            form,
            reduced,
        ))
    }

    pub(super) fn compile_variant(
        &mut self,
        label: &str,
        payload: Option<&Expr>,
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let declared = match expected {
            Some(ty @ DslType::Variant { alternatives, tail }) => {
                let payload = alternatives.get(label);
                if payload.is_none() && tail.is_none() {
                    return Err(error(
                        "dsl.variant-label",
                        span,
                        format!("`{ty}` has no alternative `:{label}`"),
                    ));
                }
                payload
            }
            _ => None,
        };
        let payload = payload
            .map(|value| self.compile_expected(value, span, declared))
            .transpose()?;
        let payload_type = payload
            .as_ref()
            .map_or(DslType::Unit, |value| value.ty.clone());
        if let Some(ty) = declared
            && !types_compatible(ty, &payload_type)
        {
            return Err(error(
                "dsl.variant-payload",
                span,
                format!("`:{label}` needs `{ty}`, found `{payload_type}`"),
            ));
        }
        let ty = DslType::Variant {
            alternatives: BTreeMap::from([(label.to_owned(), payload_type)]),
            tail: None,
        };
        let effects = merged_effects(payload.iter());
        let form = CoreForm::Variant {
            label: label.to_owned(),
            payload: payload.map(Box::new),
        };
        let reduced = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, reduced))
    }

    pub(super) fn compile_score_transform(
        &mut self,
        name: &str,
        args: &[Expr],
        kwargs: &[crate::KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if !kwargs.is_empty() {
            return Err(error(
                "dsl.score-transform-arguments",
                span,
                "use positional settings for a transform value",
            ));
        }
        let arguments = args
            .iter()
            .map(|arg| self.compile_expr(arg, span))
            .collect::<Result<Vec<_>, _>>()?;
        let effects = merged_effects(&arguments);
        let form = CoreForm::ScoreTransform {
            name: name.to_owned(),
            arguments,
        };
        Ok(self.node(span, score_transform_type(), effects, form, None))
    }

    pub(super) fn in_value_scope<T>(
        &mut self,
        names: BTreeMap<String, DslType>,
        f: impl FnOnce(&mut Self) -> Result<T, CompileDiagnostic>,
    ) -> Result<T, CompileDiagnostic> {
        let saved = names
            .into_iter()
            .map(|(name, ty)| {
                let old = self.bindings.insert(
                    name.clone(),
                    Binding {
                        ty,
                        core: None,
                        origin: local_origin(&name),
                    },
                );
                (name, old)
            })
            .collect::<Vec<_>>();
        let result = f(self);
        for (name, old) in saved {
            if let Some(binding) = old {
                self.bindings.insert(name, binding);
            } else {
                self.bindings.remove(&name);
            }
        }
        result
    }

    pub(super) fn compile_bool(&mut self, flag: bool, span: Span) -> CoreExpr {
        self.literal(span, DslType::Bool, PackageValue::Bool(flag))
    }
}

fn check_score_type(
    expected: &DslType,
    term: &CoreExpr,
    span: Span,
) -> Result<(), CompileDiagnostic> {
    super::checked_effects::require_handled(term, "score position")?;
    if &term.ty == expected {
        Ok(())
    } else {
        Err(error(
            "dsl.score-value-type",
            span,
            format!("score position needs `{expected}`, found `{}`", term.ty),
        ))
    }
}

fn check_coverage(
    cases: &[crate::MatchCase],
    ty: &DslType,
    span: Span,
) -> Result<(), CompileDiagnostic> {
    let DslType::Variant { alternatives, tail } = ty else {
        return Ok(());
    };
    if cases.iter().any(|case| {
        case.guard.is_none()
            && matches!(
                case.pat,
                MatchPattern::Wildcard | MatchPattern::Identifier { .. }
            )
    }) {
        return Ok(());
    }
    if tail.is_some() {
        return Err(error(
            "dsl.open-variant-match",
            span,
            "an open variant needs an unguarded fallback arm",
        ));
    }
    let covered = cases
        .iter()
        .filter_map(|case| covered_label(case, alternatives))
        .collect::<BTreeSet<_>>();
    let missing = alternatives
        .keys()
        .filter(|label| !covered.contains(label.as_str()))
        .map(|label| format!(":{label}"))
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(error(
            "dsl.variant-coverage",
            span,
            format!("match is missing {}", missing.join(", ")),
        ))
    }
}

fn covered_label<'a>(
    case: &'a crate::MatchCase,
    alternatives: &BTreeMap<String, DslType>,
) -> Option<&'a str> {
    if case.guard.is_some() {
        return None;
    }
    match &case.pat {
        MatchPattern::Symbol { name } if alternatives.get(name) == Some(&DslType::Unit) => {
            Some(name)
        }
        MatchPattern::Variant { label, payload } if irrefutable(payload) => Some(label),
        _ => None,
    }
}

fn irrefutable(pat: &MatchPattern) -> bool {
    match pat {
        MatchPattern::Wildcard | MatchPattern::Identifier { .. } => true,
        MatchPattern::Tuple { items } => items.iter().all(irrefutable),
        MatchPattern::Record { fields } => fields.iter().all(|field| irrefutable(&field.pat)),
        _ => false,
    }
}

pub(super) fn checked_pattern(
    pat: &MatchPattern,
    ty: &DslType,
    span: Span,
) -> Result<BTreeMap<String, DslType>, CompileDiagnostic> {
    fn bind(
        pat: &MatchPattern,
        ty: &DslType,
        span: Span,
        names: &mut BTreeMap<String, DslType>,
    ) -> Result<(), CompileDiagnostic> {
        let mismatch = || {
            error(
                "dsl.pattern-type",
                span,
                format!(
                    "pattern `{}` cannot match `{ty}`",
                    crate::unparse::unparse_match_pattern(pat)
                ),
            )
        };
        match pat {
            MatchPattern::Wildcard => {}
            MatchPattern::Identifier { name } => {
                if names.insert(name.clone(), ty.clone()).is_some() {
                    return Err(error(
                        "dsl.duplicate-binder",
                        span,
                        format!("pattern binds `{name}` more than once"),
                    ));
                }
            }
            MatchPattern::Record { fields } => {
                let types = record_fields(ty).ok_or_else(mismatch)?;
                let mut seen = BTreeSet::new();
                for field in fields {
                    if !seen.insert(&field.name) {
                        return Err(error(
                            "dsl.duplicate-field",
                            span,
                            format!("pattern repeats field `{}`", field.name),
                        ));
                    }
                    let field_ty = types.get(&field.name).ok_or_else(|| {
                        error(
                            "dsl.record-field",
                            span,
                            format!("`{ty}` has no known field `{}`", field.name),
                        )
                    })?;
                    bind(&field.pat, field_ty, span, names)?;
                }
            }
            MatchPattern::Tuple { items } => {
                let DslType::Tuple(types) = ty else {
                    return Err(mismatch());
                };
                if items.len() != types.len() {
                    return Err(mismatch());
                }
                for (item, ty) in items.iter().zip(types) {
                    bind(item, ty, span, names)?;
                }
            }
            MatchPattern::Variant { label, payload } => {
                let DslType::Variant { alternatives, .. } = ty else {
                    return Err(mismatch());
                };
                let payload_type = alternatives.get(label).ok_or_else(|| {
                    error(
                        "dsl.variant-label",
                        span,
                        format!("`{ty}` has no declared alternative `:{label}`"),
                    )
                })?;
                bind(payload, payload_type, span, names)?;
            }
            MatchPattern::Symbol { name } => {
                let fits = match ty {
                    DslType::Variant { alternatives, .. } => {
                        alternatives.get(name) == Some(&DslType::Unit)
                    }
                    DslType::Symbol => true,
                    _ => false,
                };
                if !fits {
                    return Err(mismatch());
                }
            }
            MatchPattern::Integer { .. } if *ty == DslType::Integer => {}
            MatchPattern::StringLit { .. } if *ty == DslType::Text => {}
            _ => return Err(mismatch()),
        }
        Ok(())
    }
    let mut names = BTreeMap::new();
    bind(pat, ty, span, &mut names)?;
    Ok(names)
}

fn error(code: &str, span: Span, message: impl Into<String>) -> CompileDiagnostic {
    CompileDiagnostic::new(code, span, message)
}
