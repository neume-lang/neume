//! Conservative structural checks for one-way long-form transforms.
//!
//! A `transform NAME : SRC -> TGT { lhs |-> rhs ; complement c1 c2 ... }`
//! denotes a typed one-way rewrite. The optional complement list explicitly
//! records source information that the rewrite does not emit. Before such a
//! declaration can execute, three syntactic invariants must hold:
//!
//! 1. **recoverability**: every free variable on a rewrite `lhs` must
//!    reappear on the `rhs` or in the complement list;
//! 2. **complement disjointness**: complement names must not also appear
//!    on the `rhs`;
//! 3. **single-use rebinding**: an `lhs` variable may not occur more than
//!    once on the `rhs`.
//!
//! These checks do not make the declaration a lens and do not claim
//! `GetPut`, `PutGet`, or `PutPut`. Executable lawful optics are represented
//! separately by `neume_transform::StructuralOptic`.

use std::collections::{BTreeSet, HashSet};

use crate::ast::{Expr, Program, Stmt, TransformBody, TransformRule};
use crate::schedule::ScheduleError;

/// Walk every `transform NAME : src -> tgt { ... }` long-form declaration
/// and confirm the three static rewrite invariants. The first failure
/// short-circuits with a [`ScheduleError::InvalidTransformDeclaration`].
pub fn check_transform_declarations(prog: &Program) -> Result<(), ScheduleError> {
    for stmt in &prog.statements {
        if let Stmt::TransformDecl {
            name,
            body: TransformBody::Long {
                rules, complement, ..
            },
            ..
        } = stmt
        {
            check_long_form(name, rules, complement)?;
        }
    }
    Ok(())
}

fn check_long_form(
    name: &str,
    rules: &[TransformRule],
    complement: &[String],
) -> Result<(), ScheduleError> {
    let comp_set: BTreeSet<&str> = complement.iter().map(String::as_str).collect();
    for rule in rules {
        let mut lhs_vars: BTreeSet<String> = BTreeSet::new();
        collect_free_vars(&rule.lhs, &mut lhs_vars);
        let mut rhs_vars: BTreeSet<String> = BTreeSet::new();
        collect_free_vars(&rule.rhs, &mut rhs_vars);

        // Every lhs variable must remain available on the rhs or in the
        // explicit complement.
        for v in &lhs_vars {
            if !rhs_vars.contains(v) && !comp_set.contains(v.as_str()) {
                return Err(ScheduleError::InvalidTransformDeclaration {
                    name: name.to_string(),
                    check: "recoverability",
                    message: format!(
                        "lhs variable `{v}` is dropped on the rhs and is not in the complement",
                    ),
                });
            }
        }

        // Complement names must not also appear on the rhs.
        for c in &comp_set {
            if rhs_vars.contains(*c) {
                return Err(ScheduleError::InvalidTransformDeclaration {
                    name: name.to_string(),
                    check: "complement_disjointness",
                    message: format!("complement field `{c}` also appears on the rhs"),
                });
            }
        }

        // No rhs variable may occur more than once.
        let mut seen: HashSet<String> = HashSet::new();
        let mut dup: Option<String> = None;
        visit_idents(&rule.rhs, &mut |v| {
            if !seen.insert(v.to_string()) && dup.is_none() {
                dup = Some(v.to_string());
            }
        });
        if let Some(v) = dup {
            return Err(ScheduleError::InvalidTransformDeclaration {
                name: name.to_string(),
                check: "single_use_rebinding",
                message: format!(
                    "rhs variable `{v}` occurs more than once; rebinding is non-functional",
                ),
            });
        }
    }
    Ok(())
}

fn collect_free_vars(e: &Expr, out: &mut BTreeSet<String>) {
    visit_idents(e, &mut |s| {
        out.insert(s.to_string());
    });
}

fn visit_idents(e: &Expr, f: &mut dyn FnMut(&str)) {
    match e {
        Expr::Identifier { name, .. } => f(name),
        Expr::Symbol { .. }
        | Expr::Number { .. }
        | Expr::StringLit { .. }
        | Expr::QualifiedIdent { .. }
        | Expr::PitchAtom { .. }
        | Expr::MiniString { .. }
        | Expr::Solve { .. }
        | Expr::SolveChain { .. }
        | Expr::GisWalk { .. }
        | Expr::Fraction { .. }
        | Expr::Commit { .. } => {}
        _ => {
            for child in expr_children(e) {
                visit_idents(child, f);
            }
        }
    }
}

#[allow(clippy::match_same_arms)]
pub(crate) fn expr_children(e: &Expr) -> Vec<&Expr> {
    let mut out: Vec<&Expr> = Vec::new();
    match e {
        Expr::Lambda { body, .. } | Expr::WithInstance { body, .. } => out.push(body),
        Expr::Invoke { callee, args, .. } => {
            out.push(callee);
            out.extend(args);
        }
        Expr::Variant { payload, .. } => out.extend(payload.as_deref()),
        Expr::Destructure { value, body, .. } => {
            out.push(value);
            out.push(body);
        }
        Expr::BinOp { left, right, .. } => {
            out.push(left);
            out.push(right);
        }
        Expr::Unary { operand, .. } => out.push(operand),
        Expr::Call { args, kwargs, .. } => {
            for a in args {
                out.push(a);
            }
            for kw in kwargs {
                out.push(&kw.value);
            }
        }
        Expr::Pipe { left, right, .. }
        | Expr::Compose { left, right }
        | Expr::Stack { left, right } => {
            out.push(left);
            out.push(right);
        }
        Expr::ListExpr { items }
        | Expr::TupleExpr { items }
        | Expr::WeightedChoice { items, .. }
        | Expr::Arc { items, .. } => {
            for it in items {
                out.push(it);
            }
        }
        Expr::FieldAccess { obj, .. } => out.push(obj),
        Expr::Index { obj, index } => {
            out.push(obj);
            out.push(index);
        }
        Expr::If {
            cond,
            then,
            otherwise,
        } => {
            out.push(cond);
            out.push(then);
            out.push(otherwise);
        }
        Expr::Let { value, body, .. } => {
            out.push(value);
            out.push(body);
        }
        Expr::Seed { body, .. } => out.push(body),
        Expr::Match { scrutinee, cases } => {
            out.push(scrutinee);
            for c in cases {
                out.extend(c.guard.iter());
                out.push(&c.body);
            }
        }
        Expr::Quote { transform, .. } => out.push(transform),
        Expr::At { inner, .. } => out.push(inner),
        Expr::Perform { args, .. } => {
            for a in args {
                out.push(a);
            }
        }
        Expr::Branch { body, .. } => out.push(body),
        Expr::Automate { from, to, span, .. } => {
            out.push(from);
            out.push(to);
            out.push(span);
        }
        Expr::LoopForever { body } | Expr::Cycle { body } => out.push(body),
        Expr::RecordExpr { fields, .. } => {
            for kw in fields {
                out.push(&kw.value);
            }
        }
        Expr::Do { body } => {
            for step in body {
                match step {
                    crate::ast::DoStmt::Let { value, .. }
                    | crate::ast::DoStmt::Yield { value }
                    | crate::ast::DoStmt::Expr { value } => out.push(value),
                }
            }
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Program {
        crate::walk::parse(src).expect("parse")
    }

    #[test]
    fn dropped_lhs_var_fails_recoverability() {
        let src = "transform drop : raga -> diatonic where\n    x \u{21A6} C\n";
        let prog = parse(src);
        let err = check_transform_declarations(&prog).expect_err("should fail");
        match err {
            ScheduleError::InvalidTransformDeclaration { check, .. } => {
                assert_eq!(check, "recoverability");
            }
            other => panic!("expected invalid transform declaration, got {other:?}"),
        }
    }

    #[test]
    fn dropped_lhs_var_with_complement_passes() {
        let src = "transform proj : raga -> diatonic where\n    x \u{21A6} C\n    complement x\n";
        let prog = parse(src);
        check_transform_declarations(&prog).expect("complement carries dropped var");
    }

    #[test]
    fn short_form_transform_is_ignored() {
        let prog = parse("transform twice = __in__\n");
        check_transform_declarations(&prog).expect("short-form has no structural checks");
    }
}
