//! Lower ergonomic authoring declarations into the stable core AST.
//!
//! The scheduler and semantic bridges consume the core forms. The parser and
//! unparser retain the ergonomic forms so formatting does not erase author
//! intent, while `neume expand` exposes this lowering directly.

use crate::ast::{AttrEntry, AttrValue, BusBody, Expr, KwArg, Program, Span, Stmt};

/// Expand ergonomic declarations into core bus, binding, and voice
/// declarations.
#[must_use]
pub fn desugar_program(program: &Program) -> Program {
    let mut statements = Vec::new();
    for (index, statement) in program.statements.iter().enumerate() {
        desugar_statement(statement, index, &mut statements);
    }
    Program { statements }
}

fn percussion_attrs(percussion: bool) -> Vec<AttrEntry> {
    if percussion {
        vec![AttrEntry {
            key: "ch".to_owned(),
            value: AttrValue::Integer(10),
        }]
    } else {
        Vec::new()
    }
}

fn desugar_statement(statement: &Stmt, index: usize, output: &mut Vec<Stmt>) {
    match statement {
        Stmt::InstrumentDecl {
            span,
            name,
            target,
            percussion,
        } => output.push(Stmt::BusDecl {
            span: *span,
            name: name.clone(),
            body: BusBody::Target(target.clone()),
            attrs: percussion_attrs(*percussion),
        }),
        Stmt::InlineVoiceDecl {
            span,
            name,
            target,
            percussion,
            body,
        } => {
            let bus = format!("__{name}_target");
            output.push(Stmt::BusDecl {
                span: *span,
                name: bus.clone(),
                body: BusBody::Target(target.clone()),
                attrs: percussion_attrs(*percussion),
            });
            output.push(Stmt::VoiceDecl {
                span: *span,
                name: name.clone(),
                bus,
                body: body.clone(),
            });
        }
        Stmt::RoleVoicesDecl {
            span,
            source,
            scheme,
            bindings,
        } => {
            let source_name = format!("__roles_{index}_source");
            output.push(Stmt::LetDecl {
                span: *span,
                name: source_name.clone(),
                value: source.clone(),
            });
            for binding in bindings {
                output.push(Stmt::VoiceDecl {
                    span: *span,
                    name: binding.voice.clone(),
                    bus: binding.bus.clone(),
                    body: Expr::Pipe {
                        span: *span,
                        left: Box::new(Expr::Identifier {
                            span: Span::default(),
                            name: source_name.clone(),
                        }),
                        right: Box::new(Expr::Call {
                            span: Span::default(),
                            func: "role".to_owned(),
                            args: vec![
                                Expr::Symbol {
                                    name: scheme.clone(),
                                },
                                Expr::Symbol {
                                    name: binding.role.clone(),
                                },
                            ],
                            kwargs: Vec::<KwArg>::new(),
                        }),
                    },
                });
            }
        }
        Stmt::ModuleDecl {
            span,
            name,
            params,
            signature,
            extends,
            exports,
            body,
        } => {
            let nested = desugar_program(&Program {
                statements: body.clone(),
            });
            output.push(Stmt::ModuleDecl {
                span: *span,
                name: name.clone(),
                params: params.clone(),
                signature: signature.clone(),
                extends: extends.clone(),
                exports: exports.clone(),
                body: nested.statements,
            });
        }
        other => output.push(other.clone()),
    }
}

#[cfg(test)]
mod tests {
    use neume_bus::PortKind;

    use super::*;
    use crate::ast::{BusTarget, RoleVoiceBinding};

    fn synth(name: &str) -> BusTarget {
        BusTarget {
            kind: PortKind::Synth,
            value: name.to_owned(),
            plugin: None,
            preset: None,
        }
    }

    #[test]
    fn percussion_and_inline_targets_lower_to_core_buses() {
        let program = Program {
            statements: vec![
                Stmt::InstrumentDecl {
                    span: Span::default(),
                    name: "tabla".to_owned(),
                    target: synth("default"),
                    percussion: true,
                },
                Stmt::InlineVoiceDecl {
                    span: Span::default(),
                    name: "lead".to_owned(),
                    target: synth("pluck"),
                    percussion: false,
                    body: Expr::MiniString {
                        source: "c4".to_owned(),
                    },
                },
            ],
        };
        let expanded = desugar_program(&program);
        assert_eq!(expanded.statements.len(), 3);
        assert!(matches!(
            &expanded.statements[0],
            Stmt::BusDecl { name, attrs, .. } if name == "tabla" && attrs.len() == 1
        ));
        assert!(matches!(
            &expanded.statements[2],
            Stmt::VoiceDecl { name, bus, .. }
                if name == "lead" && bus == "__lead_target"
        ));
    }

    #[test]
    fn role_expansion_reuses_one_source_binding() {
        let program = Program {
            statements: vec![Stmt::RoleVoicesDecl {
                span: Span::default(),
                source: Expr::MiniString {
                    source: "60 62".to_owned(),
                },
                scheme: "pair".to_owned(),
                bindings: vec![
                    RoleVoiceBinding {
                        role: "left".to_owned(),
                        voice: "left_part".to_owned(),
                        bus: "left_bus".to_owned(),
                    },
                    RoleVoiceBinding {
                        role: "right".to_owned(),
                        voice: "right_part".to_owned(),
                        bus: "right_bus".to_owned(),
                    },
                ],
            }],
        };
        let expanded = desugar_program(&program);
        assert!(matches!(expanded.statements[0], Stmt::LetDecl { .. }));
        assert_eq!(
            expanded
                .statements
                .iter()
                .filter(|statement| matches!(statement, Stmt::VoiceDecl { .. }))
                .count(),
            2
        );
    }
}
