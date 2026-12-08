//! First-class compositional lenses and finite checks of their laws.

use std::collections::{BTreeMap, BTreeSet};

use neume_package::PackageValue;

use super::{
    CompileDiagnostic, Compiler, CoreExpr, CoreForm, DslType, EffectClass, Expr, LensLawReport,
    Program, Span, Stmt, local_origin, merged_effects, record_fields, reduce, rows,
};
use crate::{KwArg, MatchPattern};

const MAX_LAW_CASES: usize = 16_384;
const MAX_SCORE_LAW_CASES: usize = 4 * MAX_LAW_CASES;

pub(crate) fn is_lens_call(name: &str) -> bool {
    matches!(
        name,
        "lens" | "field_lens" | "compose_lenses" | "view" | "set" | "over"
    )
}

impl Compiler<'_> {
    pub(super) fn compile_lens_call(
        &mut self,
        name: &str,
        args: &[Expr],
        kwargs: &[KwArg],
        expected: Option<&DslType>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if !kwargs.is_empty() {
            return Err(error(span, "lens operations take positional arguments"));
        }
        match (name, args) {
            ("field_lens", [Expr::Symbol { name }]) => {
                let Some(DslType::Lens { whole, .. }) = expected else {
                    return Err(error(
                        span,
                        "give field_lens(:field) a Lens annotation or write field_lens(record, :field)",
                    ));
                };
                self.field_lens(whole, name, span)
            }
            ("field_lens", [witness, Expr::Symbol { name }]) => {
                let identities = self.identities.len();
                let witness = self.compile_expr(witness, span);
                self.identities.truncate(identities);
                let witness = witness?;
                if !pure(&witness) {
                    return Err(error(span, "the field lens type witness must be pure"));
                }
                self.field_lens(&witness.ty, name, span)
            }
            ("lens", [get, put]) => self.authored_lens(get, put, expected, span),
            ("compose_lenses", [outer, inner]) => {
                let outer = self.compile_expr(outer, span)?;
                let inner = self.compile_expr(inner, span)?;
                self.compose_lenses(outer, inner, span)
            }
            ("view", [lens, whole]) => {
                let lens = self.compile_expr(lens, span)?;
                let whole = self.compile_expr(whole, span)?;
                self.lens_method(lens, whole, None, span)
            }
            ("set" | "over", [lens, whole, edit]) => {
                let lens = self.compile_expr(lens, span)?;
                let whole = self.compile_expr(whole, span)?;
                let (_, part) = specialize(&lens.ty, &whole.ty, span)?;
                if name == "set" {
                    let part = self.compile_expected(edit, span, Some(&part))?;
                    self.lens_method(lens, whole, Some(part), span)
                } else {
                    let editor = function_type(vec![part.clone()], part);
                    let edit = self.compile_expected(edit, span, Some(&editor))?;
                    self.over_lens(lens, whole, edit, span)
                }
            }
            _ => Err(error(span, format!("invalid arguments to `{name}`"))),
        }
    }

    fn authored_lens(
        &mut self,
        get: &Expr,
        put: &Expr,
        expected: Option<&DslType>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let signature = expected.and_then(|ty| match ty {
            DslType::Lens { whole, part } => {
                Some(function_type(vec![*whole.clone()], *part.clone()))
            }
            _ => None,
        });
        let get = self.compile_expected(get, span, signature.as_ref())?;
        let DslType::Function {
            parameters,
            result,
            row,
        } = &get.ty
        else {
            return Err(error(
                span,
                "the lens getter must be a pure function of the whole",
            ));
        };
        let [whole] = parameters.as_slice() else {
            return Err(error(span, "the lens getter must take one whole"));
        };
        if !row.is_empty() || !pure(&get) {
            return Err(error(span, "the lens getter must be pure"));
        }
        let ty = lens_type(whole.clone(), *result.clone());
        let signature = function_type(vec![whole.clone(), *result.clone()], whole.clone());
        let put = self.compile_expected(put, span, Some(&signature))?;
        if put.ty != signature || !pure(&put) {
            return Err(error(
                span,
                format!("the lens setter must be a pure `{signature}`"),
            ));
        }
        Ok(self.lens_value(ty, get, put, span))
    }

    fn field_lens(
        &mut self,
        whole_type: &DslType,
        field: &str,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let part = record_fields(whole_type)
            .and_then(|fields| fields.get(field))
            .ok_or_else(|| {
                error(
                    span,
                    format!("`{whole_type}` has no record field `{field}`"),
                )
            })?;
        let whole = self.lens_local("whole", whole_type, span);
        let replacement = self.lens_local("replacement", part, span);
        let get_body = self.node(
            span,
            part.clone(),
            BTreeSet::new(),
            CoreForm::Project {
                record: Box::new(whole.clone()),
                field: field.to_owned(),
            },
            None,
        );
        let put_body = self.node(
            span,
            whole_type.clone(),
            BTreeSet::new(),
            CoreForm::UpdateRecord {
                record: Box::new(whole),
                fields: BTreeMap::from([(field.to_owned(), replacement)]),
            },
            None,
        );
        let get = self.lens_function(&[("whole", whole_type)], get_body, span);
        let put = self.lens_function(
            &[("whole", whole_type), ("replacement", part)],
            put_body,
            span,
        );
        Ok(self.lens_value(lens_type(whole_type.clone(), part.clone()), get, put, span))
    }

    fn compose_lenses(
        &mut self,
        outer: CoreExpr,
        inner: CoreExpr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let DslType::Lens {
            whole,
            part: middle,
        } = &outer.ty
        else {
            return Err(error(
                span,
                "compose_lenses needs an outer and an inner lens",
            ));
        };
        let (updated_middle, part) = specialize(&inner.ty, middle, span)?;
        if updated_middle != **middle {
            return Err(error(
                span,
                format!(
                    "the inner lens writes `{updated_middle}`, but the outer lens focuses `{middle}`"
                ),
            ));
        }
        let whole_type = *whole.clone();
        let outer_ref = self.lens_local("outer", &outer.ty, span);
        let inner_ref = self.lens_local("inner", &inner.ty, span);
        let whole = self.lens_local("whole", &whole_type, span);
        let replacement = self.lens_local("replacement", &part, span);
        let current = self.lens_method(outer_ref.clone(), whole.clone(), None, span)?;
        let get_body = self.lens_method(inner_ref.clone(), current.clone(), None, span)?;
        let edited = self.lens_method(inner_ref, current, Some(replacement), span)?;
        let put_body = self.lens_method(outer_ref, whole, Some(edited), span)?;
        let get = self.lens_function(&[("whole", &whole_type)], get_body, span);
        let put = self.lens_function(
            &[("whole", &whole_type), ("replacement", &part)],
            put_body,
            span,
        );
        let result = self.lens_value(lens_type(whole_type, part), get, put, span);
        let result = self.bind_lens_local("inner", inner, result, span)?;
        self.bind_lens_local("outer", outer, result, span)
    }

    fn over_lens(
        &mut self,
        lens: CoreExpr,
        whole: CoreExpr,
        edit: CoreExpr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let focus = self.lens_local("focus", &lens.ty, span);
        let source = self.lens_local("source", &whole.ty, span);
        let current = self.lens_method(focus.clone(), source.clone(), None, span)?;
        let edited = self.compile_invocation(edit, vec![current], &BTreeMap::new(), span)?;
        let result = self.lens_method(focus, source, Some(edited), span)?;
        let result = self.bind_lens_local("source", whole, result, span)?;
        self.bind_lens_local("focus", lens, result, span)
    }

    fn lens_method(
        &mut self,
        lens: CoreExpr,
        whole: CoreExpr,
        part: Option<CoreExpr>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let (whole_type, part_type) = specialize(&lens.ty, &whole.ty, span)?;
        let (field, ty, args) = if let Some(part) = part {
            (
                "put",
                function_type(vec![whole_type.clone(), part_type], whole_type),
                vec![whole, part],
            )
        } else {
            (
                "get",
                function_type(vec![whole_type], part_type),
                vec![whole],
            )
        };
        let method = self.node(
            span,
            ty,
            lens.effects.clone(),
            CoreForm::Project {
                record: Box::new(lens),
                field: field.to_owned(),
            },
            None,
        );
        self.compile_invocation(method, args, &BTreeMap::new(), span)
    }

    fn lens_value(&mut self, ty: DslType, get: CoreExpr, put: CoreExpr, span: Span) -> CoreExpr {
        self.node(
            span,
            ty,
            merged_effects([&get, &put]),
            CoreForm::Record(BTreeMap::from([
                ("get".to_owned(), get),
                ("put".to_owned(), put),
            ])),
            None,
        )
    }

    fn lens_function(
        &mut self,
        params: &[(&str, &DslType)],
        body: CoreExpr,
        span: Span,
    ) -> CoreExpr {
        let parameters = params
            .iter()
            .map(|(name, ty)| (internal(name), (*ty).clone()))
            .collect();
        let ty = function_type(
            params.iter().map(|(_, ty)| (*ty).clone()).collect(),
            body.ty.clone(),
        );
        self.node(
            span,
            ty,
            BTreeSet::new(),
            CoreForm::Function {
                parameters,
                body: Box::new(body),
            },
            None,
        )
    }

    fn lens_local(&mut self, name: &str, ty: &DslType, span: Span) -> CoreExpr {
        self.node(
            span,
            ty.clone(),
            BTreeSet::new(),
            CoreForm::Reference(local_origin(&internal(name))),
            None,
        )
    }

    fn bind_lens_local(
        &mut self,
        name: &str,
        value: CoreExpr,
        body: CoreExpr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let effects = merged_effects([&value, &body]);
        let ty = body.ty.clone();
        let form = CoreForm::Bind {
            pat: MatchPattern::Identifier {
                name: internal(name),
            },
            value: Box::new(value),
            body: Box::new(body),
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, value))
    }

    pub(super) fn check_lens_laws(
        &mut self,
        program: &Program,
        diagnostics: &mut Vec<CompileDiagnostic>,
    ) -> Vec<LensLawReport> {
        let mut reports = Vec::new();
        let mut remaining = MAX_SCORE_LAW_CASES;
        for stmt in &program.statements {
            let Stmt::LensLawCheck {
                span,
                name,
                wholes,
                parts,
            } = stmt
            else {
                continue;
            };
            let identities = self.identities.len();
            let result = self.check_lens_law(name, wholes, parts, &mut remaining, *span);
            self.identities.truncate(identities);
            match result {
                Ok(report) => reports.push(report),
                Err(diagnostic) => diagnostics.push(diagnostic),
            }
        }
        reports
    }

    fn check_lens_law(
        &mut self,
        name: &str,
        wholes: &Expr,
        parts: &Expr,
        remaining: &mut usize,
        span: Span,
    ) -> Result<LensLawReport, CompileDiagnostic> {
        let core = self
            .definitions
            .get(name)
            .ok_or_else(|| error(span, format!("no named lens `{name}`")))?;
        let DslType::Lens { whole, .. } = &core.ty else {
            return Err(error(span, format!("`{name}` is not a lens")));
        };
        if !pure(core) {
            return Err(error(span, "the named lens must be pure"));
        }
        let ty = core.ty.clone();
        let (whole_type, wholes) = self.lens_domain(wholes, whole.clone(), span)?;
        let (_, part) = specialize(&ty, &whole_type, span)?;
        let (_, parts) = self.lens_domain(parts, Box::new(part), span)?;
        let cases = wholes
            .len()
            .checked_mul(1 + parts.len() + parts.len() * parts.len())
            .filter(|cases| *cases <= MAX_LAW_CASES && *cases <= *remaining)
            .ok_or_else(|| error(span, "lens check exceeds the finite law comparison budget"))?;
        *remaining -= cases;
        reduce::check_lens_laws(
            name,
            &self.definitions[name],
            span,
            &wholes,
            &parts,
            &self.definitions,
            self.providers,
        )?;
        let domain_id = super::stable_bytes_id(
            &serde_json::to_vec(&[&wholes, &parts]).expect("finite lens domains serialize"),
        );
        Ok(LensLawReport {
            lens: name.to_owned(),
            wholes: wholes.len(),
            parts: parts.len(),
            cases,
            domain_id,
        })
    }

    fn lens_domain(
        &mut self,
        source: &Expr,
        expected: Box<DslType>,
        span: Span,
    ) -> Result<(DslType, Vec<PackageValue>), CompileDiagnostic> {
        let expected = DslType::List(expected);
        let core = self.compile_expected(source, span, Some(&expected))?;
        let invalid = || {
            error(
                span,
                format!(
                    "give a nonempty finite list fitting `{expected}` with comparable, closed data"
                ),
            )
        };
        let DslType::List(item) = &core.ty else {
            return Err(invalid());
        };
        if !pure(&core) || !comparable(item) || !rows::types_compatible(&expected, &core.ty) {
            return Err(invalid());
        }
        let Some(PackageValue::List(values)) = core.value else {
            return Err(invalid());
        };
        if values.is_empty() || values.len() > MAX_LAW_CASES {
            return Err(invalid());
        }
        Ok((*item.clone(), values))
    }
}

fn internal(name: &str) -> String {
    format!("$lens.{name}")
}

fn pure(core: &CoreExpr) -> bool {
    core.effects
        .iter()
        .all(|effect| *effect == EffectClass::Pure)
}

fn lens_type(whole: DslType, part: DslType) -> DslType {
    DslType::Lens {
        whole: Box::new(whole),
        part: Box::new(part),
    }
}

fn function_type(parameters: Vec<DslType>, result: DslType) -> DslType {
    DslType::Function {
        parameters,
        result: Box::new(result),
        row: super::EffectRow::default(),
    }
}

fn specialize(
    lens: &DslType,
    actual: &DslType,
    span: Span,
) -> Result<(DslType, DslType), CompileDiagnostic> {
    let DslType::Lens { whole, part } = lens else {
        return Err(error(span, format!("expected a lens, found `{lens}`")));
    };
    let mut bindings = rows::Substitutions::default();
    rows::unify(whole, actual, &mut bindings).map_err(|detail| error(span, detail))?;
    let whole = rows::substitute(whole, &bindings).map_err(|detail| error(span, detail))?;
    let part = rows::substitute(part, &bindings).map_err(|detail| error(span, detail))?;
    Ok((whole, part))
}

fn comparable(ty: &DslType) -> bool {
    match ty {
        DslType::Axis(_) | DslType::Index(_) | DslType::IndexMap { .. } => true,
        DslType::List(item) | DslType::Family { item, .. } => comparable(item),
        DslType::Tuple(items) => items.iter().all(comparable),
        DslType::Record(fields)
        | DslType::FamilyBy { slots: fields, .. }
        | DslType::Variant {
            alternatives: fields,
            tail: None,
        } => fields.values().all(comparable),
        _ => crate::runtime_providers::portable_type(ty),
    }
}

fn error(span: Span, message: impl Into<String>) -> CompileDiagnostic {
    CompileDiagnostic::new("dsl.lens", span, message)
}
