//! Finite checks of authored effect laws during score preparation.

use std::collections::BTreeMap;

use neume_package::PackageValue;

use super::{
    CompileDiagnostic, Compiler, CoreExpr, DslType, EffectClass, EffectLawReport, EffectRow, Expr,
    Program, Span, Stmt, checked_effects, reduce,
};
use crate::runtime_providers::{matches_value, portable_type};

const MAX_CASES: usize = 128 * 128;
const MAX_SCORE_CASES: usize = 4 * MAX_CASES;

struct Law<'a> {
    left: &'a str,
    right: &'a str,
    parameters: Vec<DslType>,
    result: DslType,
}

struct Check<'a> {
    instance: &'a str,
    name: &'a str,
    handler: &'a str,
    domains: &'a [Expr],
    span: Span,
}

impl Compiler<'_> {
    pub(super) fn check_effect_laws(
        &mut self,
        program: &Program,
        diagnostics: &mut Vec<CompileDiagnostic>,
    ) -> Vec<EffectLawReport> {
        let mut laws = BTreeMap::new();
        for statement in &program.statements {
            let Stmt::EffectLawDecl {
                span,
                instance,
                name,
                left,
                right,
            } = statement
            else {
                continue;
            };
            let key = (instance.as_str(), name.as_str());
            let result = if laws.contains_key(&key) {
                Err(CompileDiagnostic::new(
                    "dsl.duplicate-effect-law",
                    *span,
                    format!("effect law `{instance}.{name}` is declared more than once"),
                ))
            } else {
                self.declare_law(instance, left, right, *span)
            };
            match result {
                Ok(law) => {
                    laws.insert(key, law);
                }
                Err(error) => diagnostics.push(error),
            }
        }
        if !diagnostics.is_empty() {
            return Vec::new();
        }

        let mut reports = Vec::new();
        let mut remaining = MAX_SCORE_CASES;
        for statement in &program.statements {
            let Stmt::HandlerLawCheck {
                span,
                instance,
                name,
                handler,
                domains,
            } = statement
            else {
                continue;
            };
            let Some(law) = laws.get(&(instance.as_str(), name.as_str())) else {
                diagnostics.push(CompileDiagnostic::new(
                    "dsl.unknown-effect-law",
                    *span,
                    format!("no effect law named `{instance}.{name}`"),
                ));
                continue;
            };
            let check = Check {
                instance,
                name,
                handler,
                domains,
                span: *span,
            };
            match self.run_law_check(&check, law, &mut remaining) {
                Ok(report) => reports.push(report),
                Err(error) => diagnostics.push(error),
            }
        }
        reports
    }

    fn declare_law<'a>(
        &self,
        instance: &str,
        left: &'a str,
        right: &'a str,
        span: Span,
    ) -> Result<Law<'a>, CompileDiagnostic> {
        if !self.checked_effects.contains_key(instance) {
            return Err(CompileDiagnostic::new(
                "dsl.effect-law-instance",
                span,
                format!("no effect instance named `{instance}`"),
            ));
        }
        let invalid = || {
            CompileDiagnostic::new(
                "dsl.effect-law-signature",
                span,
                format!(
                    "law sides `{left}` and `{right}` need the same closed data parameters and result, with a closed effect row over `{instance}`"
                ),
            )
        };
        let DslType::Function {
            parameters,
            result,
            row,
        } = &self.law_definition(left, span)?.ty
        else {
            return Err(invalid());
        };
        let DslType::Function {
            parameters: other,
            result: other_result,
            row: other_row,
        } = &self.law_definition(right, span)?.ty
        else {
            return Err(invalid());
        };
        if parameters != other
            || result != other_result
            || !parameters.iter().all(portable_type)
            || !portable_type(result)
            || ![row, other_row].into_iter().all(|row| {
                row.tails.is_empty() && row.named_instances().all(|name| name == instance)
            })
            || !(row.names_instance(instance) || other_row.names_instance(instance))
        {
            return Err(invalid());
        }
        Ok(Law {
            left,
            right,
            parameters: parameters.clone(),
            result: result.as_ref().clone(),
        })
    }

    fn law_definition(&self, name: &str, span: Span) -> Result<&CoreExpr, CompileDiagnostic> {
        let Some(core) = self.definitions.get(name) else {
            return Err(CompileDiagnostic::new(
                "dsl.effect-law-definition",
                span,
                format!("no definition named `{name}`"),
            ));
        };
        if core
            .effects
            .iter()
            .any(|effect| *effect != EffectClass::Pure)
        {
            return Err(CompileDiagnostic::new(
                "dsl.effect-law-definition",
                span,
                format!("preparing `{name}` for a law check must be pure"),
            ));
        }
        Ok(core)
    }

    fn run_law_check(
        &mut self,
        check: &Check<'_>,
        law: &Law<'_>,
        remaining: &mut usize,
    ) -> Result<EffectLawReport, CompileDiagnostic> {
        let span = check.span;
        if check.domains.len() != law.parameters.len() {
            return Err(law_domain_error(
                span,
                format!(
                    "give one domain per law parameter (expected {}, found {})",
                    law.parameters.len(),
                    check.domains.len(),
                ),
            ));
        }
        let retained_identities = self.identities.len();
        let domains = self.law_domains(check, law);
        // Domain expressions reduce to input data. Their temporary core
        // terms do not survive in the elaborated program.
        self.identities.truncate(retained_identities);
        let (domains, cases) = domains?;
        *remaining = remaining.checked_sub(cases).ok_or_else(|| {
            law_domain_error(
                span,
                format!("score exceeds {MAX_SCORE_CASES} law assignments"),
            )
        })?;
        let left = self.law_definition(law.left, span)?;
        let right = self.law_definition(law.right, span)?;
        let handler = self.law_definition(check.handler, span)?;
        let factory_arity = check_handler(check, law, handler, [left, right])?;
        let label = format!("{}.{}", check.instance, check.name);
        let plan = reduce::LawCheck {
            label: &label,
            handler_name: check.handler,
            span,
            handler,
            factory_arity,
            sides: [left, right],
            result: &law.result,
            domains: &domains,
            cases,
        };
        reduce::check_effect_law(&plan, &self.definitions, self.providers)?;
        let domain_id = super::stable_bytes_id(
            &serde_json::to_vec(&domains).expect("portable law domains serialize"),
        );
        Ok(EffectLawReport {
            law: label,
            handler: check.handler.to_owned(),
            left: law.left.to_owned(),
            right: law.right.to_owned(),
            cases,
            domain_id,
        })
    }

    fn law_domains(
        &mut self,
        check: &Check<'_>,
        law: &Law<'_>,
    ) -> Result<(Vec<Vec<PackageValue>>, usize), CompileDiagnostic> {
        let mut cases = 1;
        let mut domains = Vec::new();
        for (source, expected) in check.domains.iter().zip(&law.parameters) {
            let values = self.law_domain(source, expected, check.span, MAX_CASES / cases)?;
            cases *= values.len();
            domains.push(values);
        }
        Ok((domains, cases))
    }

    fn law_domain(
        &mut self,
        source: &Expr,
        expected: &DslType,
        span: Span,
        limit: usize,
    ) -> Result<Vec<PackageValue>, CompileDiagnostic> {
        let span = source.span().unwrap_or(span);
        if let Expr::Call {
            func, args, kwargs, ..
        } = source
            && func == "range"
            && !self.bindings.contains_key(func)
            && !self.exposed.contains_key(func)
        {
            let [start, end] = args.as_slice() else {
                return Err(law_domain_error(span, "write range(first, last)"));
            };
            if !kwargs.is_empty() || *expected != DslType::Integer {
                return Err(law_domain_error(
                    span,
                    "range(first, last) is an Integer domain",
                ));
            }
            let [PackageValue::Integer(start), PackageValue::Integer(end)] = [
                self.law_constant(start, span)?,
                self.law_constant(end, span)?,
            ] else {
                return Err(law_domain_error(
                    span,
                    "range endpoints must be constant integers",
                ));
            };
            if start > end {
                return Err(law_domain_error(span, "range starts after its end"));
            }
            if i128::from(end) - i128::from(start) >= limit as i128 {
                return Err(case_limit(span));
            }
            return Ok((start..=end).map(PackageValue::Integer).collect());
        }
        let PackageValue::List(values) = self.law_constant(source, span)? else {
            return Err(law_domain_error(
                span,
                "give a finite list or range(first, last)",
            ));
        };
        if values.len() > limit {
            return Err(case_limit(span));
        }
        if values.is_empty() || !values.iter().all(|value| matches_value(expected, value)) {
            return Err(law_domain_error(
                span,
                format!("give a nonempty list of `{expected}` values"),
            ));
        }
        Ok(values)
    }

    fn law_constant(
        &mut self,
        source: &Expr,
        span: Span,
    ) -> Result<PackageValue, CompileDiagnostic> {
        let value = self.compile_expr(source, span)?;
        if value
            .effects
            .iter()
            .all(|effect| *effect == EffectClass::Pure)
            && let Some(constant) = value.value
        {
            return Ok(constant);
        }
        Err(law_domain_error(
            span,
            "law domains must be pure, finite data",
        ))
    }
}

fn check_handler(
    check: &Check<'_>,
    law: &Law<'_>,
    handler: &CoreExpr,
    sides: [&CoreExpr; 2],
) -> Result<Option<usize>, CompileDiagnostic> {
    let invalid = |hint: &str| {
        CompileDiagnostic::new(
            "dsl.effect-law-handler",
            check.span,
            format!(
                "cannot check `{}.{name}` using `{handler}`: {hint}",
                check.instance,
                name = check.name,
                handler = check.handler
            ),
        )
    };
    let (ty, arity) = match &handler.ty {
        DslType::Function {
            parameters,
            result,
            row,
        } => {
            if !row.is_empty() || !law.parameters.starts_with(parameters) {
                return Err(invalid(
                    "handler factory must be pure and take the first law parameters in order",
                ));
            }
            (result.as_ref(), Some(parameters.len()))
        }
        ty => (ty, None),
    };
    let Some(layers) = checked_effects::handler_layers(ty) else {
        return Err(invalid("expected a handler, stack, or handler factory"));
    };
    let mut covers_instance = false;
    let [mut left, mut right] = sides.map(|side| {
        let DslType::Function { row, .. } = &side.ty else {
            unreachable!("validated law")
        };
        row.clone().into_effects().collect()
    });
    for layer in layers.iter().rev() {
        let DslType::Handler {
            instance,
            answer,
            row,
            forward,
        } = layer
        else {
            unreachable!("checked handler stack");
        };
        if answer
            .as_deref()
            .is_some_and(|answer| answer != &law.result)
        {
            return Err(invalid("handler answer must match the law result"));
        }
        if !row.tails.is_empty() {
            return Err(invalid("handler clause rows must be closed"));
        }
        let total = forward.is_empty();
        covers_instance |= total && instance == check.instance;
        left = checked_effects::residual(left, instance, total);
        left.extend(row.clone().into_effects());
        right = checked_effects::residual(right, instance, total);
        right.extend(row.clone().into_effects());
    }
    if !covers_instance
        || !EffectRow::from_effects(&left).is_empty()
        || !EffectRow::from_effects(&right).is_empty()
    {
        return Err(invalid(
            "the stack must handle the law's effect and every remaining request",
        ));
    }
    Ok(arity)
}

fn case_limit(span: Span) -> CompileDiagnostic {
    law_domain_error(
        span,
        format!("a check can cover at most {MAX_CASES} assignments"),
    )
}

fn law_domain_error(span: Span, message: impl Into<String>) -> CompileDiagnostic {
    CompileDiagnostic::new("dsl.effect-law-domain", span, message)
}
