//! Module-body merging pre-pass.
//!
//! A `module NAME extends A, B exports X, Y body end` block declares
//! a *named scope* whose body statements are local to the module. To
//! make the module's exports visible in the surrounding program, we
//! lift the body's `Stmt::LetDecl`, `Stmt::BusDecl`, `Stmt::TransformDecl`,
//! `Stmt::VoiceDecl`, `Stmt::CueDecl`, `Stmt::OnCueDecl`, and
//! `Stmt::ModDecl` declarations out of the module body and into the
//! parent program, filtered by the module's `exports` list (when
//! non-empty).
//!
//! The pass is a structural transformation: it does not evaluate any
//! expression and does not enforce theory-level pushouts (that work
//! is done separately by `theory_check::check_module_pushouts`). The
//! intent is purely to make the *value-level* bindings reachable so
//! a downstream `voice v on bus = subj` reference resolves when
//! `subj` was declared inside a module body.
//!
//! Modules with parameters (`module foo(p1, p2)`) are rejected at
//! schedule time by [`check_parametric_modules`]: lifting a
//! parametric module's body into the host scope would discard its
//! parameter list and silently change the program's meaning, so the
//! merge pass runs only on programs whose modules are all
//! parameterless.
//!
//! Module-on-module nesting is supported: a `Stmt::ModuleDecl` inside
//! a module body is recursively merged at the same level.

use std::collections::BTreeSet;

use crate::ast::{Program, Stmt};
use crate::schedule::ScheduleError;

/// Return [`ScheduleError::ParametricModule`] for the first
/// `Stmt::ModuleDecl` (top-level or nested inside another module
/// body) that carries a non-empty `params` list. Parametric
/// instantiation is not part of the schedule layer, so a parametric
/// module cannot be merged without dropping its parameters.
///
/// # Errors
/// Returns [`ScheduleError::ParametricModule`] naming the first
/// parametric module encountered in source order.
pub fn check_parametric_modules(prog: &Program) -> Result<(), ScheduleError> {
    check_stmts(&prog.statements)
}

fn check_stmts(stmts: &[Stmt]) -> Result<(), ScheduleError> {
    for stmt in stmts {
        if let Stmt::ModuleDecl {
            name,
            params,
            body,
            signature: None,
            ..
        } = stmt
        {
            if !params.is_empty() {
                return Err(ScheduleError::ParametricModule {
                    module: name.clone(),
                });
            }
            check_stmts(body)?;
        }
    }
    Ok(())
}

/// Walk `prog`, replace every `Stmt::ModuleDecl` with the lifted
/// (and `exports`-filtered) declarations from its body. The original
/// `ModuleDecl` is *kept* in the program so downstream theory checks
/// can still inspect the module's `extends` list; only its body's
/// exported decls are duplicated into the top level.
#[must_use]
pub fn merge_modules(prog: &Program) -> Program {
    let mut out: Vec<Stmt> = Vec::with_capacity(prog.statements.len());
    for stmt in &prog.statements {
        out.push(stmt.clone());
        if let Stmt::ModuleDecl {
            body,
            exports,
            signature: None,
            ..
        } = stmt
        {
            let exports_set: BTreeSet<&str> = exports.iter().map(String::as_str).collect();
            for inner in body {
                if let Some(name) = decl_name(inner) {
                    if exports_set.is_empty() || exports_set.contains(name) {
                        out.push(inner.clone());
                    }
                } else {
                    // Statements that introduce no single name (e.g.
                    // a nested module decl, a section) are always
                    // forwarded so the host program can still see
                    // them. The recursive pass on the merged program
                    // handles nested ModuleDecl values in turn.
                    out.push(inner.clone());
                }
            }
        }
    }
    // One more pass to catch nested modules surfaced by the first
    // pass. A bounded iteration count avoids surprises if module
    // bodies somehow cycle (they shouldn't, since the parser
    // forbids forward references at module headers).
    let mut current = Program { statements: out };
    for _ in 0..8 {
        let next = merge_one_pass(&current);
        if next == current {
            return current;
        }
        current = next;
    }
    current
}

fn merge_one_pass(prog: &Program) -> Program {
    let mut out: Vec<Stmt> = Vec::with_capacity(prog.statements.len());
    for stmt in &prog.statements {
        out.push(stmt.clone());
        if let Stmt::ModuleDecl {
            body,
            exports,
            signature: None,
            ..
        } = stmt
        {
            let exports_set: BTreeSet<&str> = exports.iter().map(String::as_str).collect();
            for inner in body {
                if let Some(name) = decl_name(inner) {
                    if exports_set.is_empty() || exports_set.contains(name) {
                        out.push(inner.clone());
                    }
                } else {
                    out.push(inner.clone());
                }
            }
        }
    }
    Program { statements: out }
}

fn decl_name(s: &Stmt) -> Option<&str> {
    match s {
        Stmt::LetDecl { name, .. }
        | Stmt::TransformDecl { name, .. }
        | Stmt::ConstraintDecl { name, .. }
        | Stmt::MacroDecl { name, .. }
        | Stmt::ModuleDecl { name, .. }
        | Stmt::VoiceDecl { name, .. }
        | Stmt::BusDecl { name, .. }
        | Stmt::CueDecl { name, .. }
        | Stmt::OnCueDecl { name, .. }
        | Stmt::ModDecl { name, .. } => Some(name),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Program {
        crate::walk::parse(src).expect("parse")
    }

    #[test]
    fn module_exports_are_lifted_to_top_level() {
        let src = concat!(
            "module lib exports subj where\n",
            "    let subj = \"60 62 64 65\"\n",
            "    let private = \"60\"\n",
        );
        let prog = parse(src);
        let merged = merge_modules(&prog);
        let let_names: Vec<&str> = merged
            .statements
            .iter()
            .filter_map(|s| match s {
                Stmt::LetDecl { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        // Only `subj` is exported; `private` is filtered out.
        assert!(let_names.contains(&"subj"));
        assert!(!let_names.contains(&"private"));
    }

    #[test]
    fn module_without_exports_lifts_everything() {
        let src = concat!(
            "module lib where\n",
            "    let a = \"60\"\n",
            "    let b = \"62\"\n",
        );
        let prog = parse(src);
        let merged = merge_modules(&prog);
        let let_names: Vec<&str> = merged
            .statements
            .iter()
            .filter_map(|s| match s {
                Stmt::LetDecl { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert!(let_names.contains(&"a"));
        assert!(let_names.contains(&"b"));
    }

    #[test]
    fn parametric_module_errors() {
        let src = concat!("module foo(x) where\n", "    let a = \"60\"\n",);
        let prog = parse(src);
        match check_parametric_modules(&prog) {
            Err(ScheduleError::ParametricModule { module }) => assert_eq!(module, "foo"),
            other => panic!("expected ParametricModule error, got {other:?}"),
        }
    }

    #[test]
    fn non_parametric_module_passes_check() {
        let src = concat!("module lib where\n", "    let a = \"60\"\n",);
        let prog = parse(src);
        assert!(check_parametric_modules(&prog).is_ok());
    }

    #[test]
    fn nested_parametric_module_errors() {
        let src = concat!(
            "module outer where\n",
            "    module inner(y) where\n",
            "        let a = \"60\"\n",
        );
        let prog = parse(src);
        match check_parametric_modules(&prog) {
            Err(ScheduleError::ParametricModule { module }) => assert_eq!(module, "inner"),
            other => panic!("expected ParametricModule error, got {other:?}"),
        }
    }
}
