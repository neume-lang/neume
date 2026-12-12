//! Names that a score contributes to a particular reference position.

use neume_dsl::{Expr, Program, Stmt, TypeExpr};

use crate::Suggestion;

#[derive(Clone, Copy)]
pub(super) enum Reference {
    Operation,
    Instance,
    Law,
    Signature,
    Module,
    Functor,
    Input,
    Voice,
    Macro,
    Value,
    Expose,
    Destination,
    SendReturn,
}

pub(super) fn suggestions(program: &Program, context: Reference, prefix: &str) -> Vec<Suggestion> {
    let items = program
        .statements
        .iter()
        .filter_map(|stmt| match (context, stmt) {
            (
                Reference::Operation,
                Stmt::EffectDecl {
                    instance,
                    operation,
                    parameters,
                    result,
                    ..
                },
            ) => {
                let name = format!("{instance}.{operation}");
                let signature = parameters
                    .iter()
                    .map(type_name)
                    .collect::<Vec<_>>()
                    .join(", ");
                Some(Suggestion::call(
                    &name,
                    "Effect operation",
                    format!(
                        "Request this operation from the current handler. ({signature}) → {}.",
                        type_name(result),
                    ),
                ))
            }
            (Reference::Instance, Stmt::EffectDecl { instance, .. }) => Some(Suggestion::named(
                instance,
                "Effect instance",
                "Use this effect's scoped identity.",
            )),
            (Reference::Law, Stmt::EffectLawDecl { instance, name, .. }) => {
                Some(Suggestion::named(
                    &format!("{instance}.{name}"),
                    "Effect law",
                    "Check a handler against this declared equation.",
                ))
            }
            (Reference::Signature, Stmt::ModuleSignatureDecl { name, members, .. }) => {
                Some(Suggestion::named(
                    name,
                    "Module signature",
                    format!("Require all {} members of this signature.", members.len()),
                ))
            }
            (Reference::Module, Stmt::ModuleDecl { name, params, .. }) if params.is_empty() => {
                Some(Suggestion::named(
                    name,
                    "Score module",
                    "Use the definitions from this module.",
                ))
            }
            (Reference::Module, Stmt::ModuleApplyDecl { name, .. }) => Some(Suggestion::named(
                name,
                "Score module",
                "Use this specialized module.",
            )),
            (Reference::Functor, Stmt::ModuleDecl { name, params, .. }) if !params.is_empty() => {
                Some(Suggestion::call(
                    name,
                    "Module functor",
                    format!("Make a module by supplying {} arguments.", params.len()),
                ))
            }
            (Reference::Input, Stmt::InputDecl { name, port, .. }) => Some(Suggestion::named(
                name,
                "MIDI input",
                format!("Receive events from a MIDI port matching {port}."),
            )),
            (
                Reference::Voice,
                Stmt::VoiceDecl { name, .. } | Stmt::InlineVoiceDecl { name, .. },
            ) => Some(Suggestion::named(
                name,
                "Voice",
                "Select this independent part of the score.",
            )),
            (
                Reference::Macro,
                Stmt::MacroDecl { name, .. } | Stmt::PerformanceMacroDecl { name, .. },
            ) => Some(Suggestion::named(
                name,
                "Performance macro",
                "Apply this mapping to musical or processing parameters.",
            )),
            (Reference::Destination, Stmt::BusDecl { name, .. }) => Some(Suggestion::named(
                name,
                "Bus",
                "Send these controller events to the named bus.",
            )),
            (
                Reference::Destination,
                Stmt::VoiceDecl { name, .. } | Stmt::InlineVoiceDecl { name, .. },
            ) => Some(Suggestion::named(
                name,
                "Voice",
                "Send these controller events to the named voice.",
            )),
            (Reference::SendReturn, Stmt::SendDecl { name, .. }) => Some(Suggestion::named(
                name,
                "Send return",
                "Route a copy of the signal to this declared effect.",
            )),
            (Reference::Value, Stmt::LetDecl { name, .. })
            | (Reference::Value, Stmt::ValueDecl { name, .. }) => Some(Suggestion::named(
                name,
                "Score binding",
                "Use the value or function defined in this score.",
            )),
            _ => None,
        })
        .filter(|item| item.insert.starts_with(prefix));
    let mut result: Vec<_> = items.collect();
    result.sort_by(|a, b| a.insert.cmp(&b.insert));
    result.dedup_by(|a, b| a.insert == b.insert);
    result
}

pub(super) fn parameters(
    program: &Program,
    cursor: usize,
    prefix: &str,
    accepts: impl Fn(&TypeExpr) -> bool,
) -> Vec<Suggestion> {
    program
        .statements
        .iter()
        .flat_map(|stmt| match stmt {
            Stmt::ValueDecl {
                span,
                params,
                value,
                ..
            } if (span.start as usize) <= cursor && cursor <= span.end as usize => {
                let callable = match value {
                    Expr::Lambda { params, .. } => params.as_slice(),
                    _ => params.as_slice(),
                };
                callable
                    .iter()
                    .filter(|param| {
                        param.name.starts_with(prefix)
                            && param.annotation.as_ref().is_none_or(&accepts)
                    })
                    .map(|param| {
                        Suggestion::named(
                            &param.name,
                            "Parameter",
                            param.annotation.as_ref().map_or_else(
                                || "Use the argument passed to this function.".into(),
                                |ty| format!("Use this function's {} argument.", type_name(ty)),
                            ),
                        )
                    })
                    .collect::<Vec<_>>()
            }
            _ => Vec::new(),
        })
        .collect()
}

pub(super) fn reference(line: &str) -> Option<Reference> {
    let words: Vec<_> = line.split_whitespace().collect();
    if line
        .rsplit_once("!{")
        .is_some_and(|(_, row)| !row.contains(['}', '|']))
        || words.ends_with(&["lacks"])
    {
        return Some(Reference::Instance);
    }
    if line.trim_start().starts_with("module ") && line.trim_end().ends_with(':') {
        return Some(Reference::Signature);
    }
    match words.as_slice() {
        ["check", "law"] => Some(Reference::Law),
        ["check", "lens"] | ["macro", _, "using"] | ["check", "law", .., "using"] => {
            Some(Reference::Value)
        }
        ["route"] => Some(Reference::Input),
        ["route", .., "->"] | ["send"] => Some(Reference::Destination),
        ["send", .., "->"] => Some(Reference::SendReturn),
        ["use", ..]
            if line.rsplit_once("exposing").is_some_and(|(_, list)| {
                list.trim_start().starts_with('[') && !list.contains(']')
            }) =>
        {
            Some(Reference::Expose)
        }
        ["module", _, "="] => Some(Reference::Functor),
        ["module", .., "extends"] => Some(Reference::Module),
        [.., "perform"] => Some(Reference::Operation),
        ["fx"] | [.., "voices"] | [.., "zoom", "voice"] => Some(Reference::Voice),
        [.., "->", "macro"] => Some(Reference::Macro),
        _ => None,
    }
}

fn type_name(ty: &TypeExpr) -> String {
    if ty.row.is_some() {
        return "record".into();
    }
    if ty.variant.is_some() {
        return "variant".into();
    }
    let name = ty.path.join(".");
    if ty.arguments.is_empty() {
        name
    } else {
        format!(
            "{name}[{}]",
            ty.arguments
                .iter()
                .map(type_name)
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}
