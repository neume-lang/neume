//! Walk a tree-sitter parse tree into the neume DSL AST.

use std::ops::ControlFlow;

use thiserror::Error;
use tree_sitter::{Node, ParseOptions, ParseState, Parser, Tree};

use neume_bus::PortKind;
use neume_solve::{AnchorRef, Explore, SearchPlan, ValOrder, VarOrder};

use crate::ast::{
    AttrEntry, AttrValue, BarRange, BindingModifier, BusBody, BusTarget, DoStmt, EffectChain,
    EventKind, Expr, HandlerClause, ImprovState, KwArg, MacroBody, MacroControl, MacroParam,
    MacroRange, MappingRule, MatchCase, MatchPattern, MidiClockBody, MidiClockRole, ModSource,
    ModuleParam, PackageUse, Program, RecordField, RoleVoiceBinding, RouteFilter, RouteTarget,
    SceneAction, SectionTheoryOverride, SectionUnit, SectionVoices, SendRouteMode, SensorIndex,
    SensorPat, SolveChainLevel, SolveChainTemplate, SolveHole, SortExpr, Span, Stmt, SurfaceClause,
    TempoCurve, TempoKind, TransformBody, TransformRule, TypeExpr, ValueParam, ZoomSelector,
};
use crate::objective_solve::{
    ObjectiveSolveSpec, ParsedObjective, ParsedObjectiveTerm, ParsedOptimizer,
};

/// Errors raised during the walk.
#[derive(Debug, Error)]
pub enum WalkError {
    /// The walker encountered an unknown node kind.
    #[error("unknown {position}: {kind} at byte {byte}")]
    UnknownNode {
        /// Where in the grammar the unknown node appeared.
        position: &'static str,
        /// The tree-sitter node `kind` string.
        kind: String,
        /// Source byte offset for diagnostics.
        byte: usize,
    },
    /// A required field was missing.
    #[error("{kind} missing required field `{field}`")]
    MissingField {
        /// Tree-sitter node kind.
        kind: String,
        /// Field name expected by the walker.
        field: &'static str,
    },
    /// A pitch atom didn't parse.
    #[error("invalid pitch atom `{token}`")]
    InvalidPitch {
        /// The pitch token text.
        token: String,
    },
    /// Tree-sitter language installation failed.
    #[error("could not install neume tree-sitter language")]
    LanguageInstall,
    /// Tree-sitter parse failed (returned `None`).
    #[error("tree-sitter parser returned no tree")]
    ParseFailed,
    /// A tree node refers to bytes outside the supplied source.
    #[error("syntax node range {range:?} falls outside the {source_bytes}-byte source")]
    InvalidSourceRange {
        /// Node byte range.
        range: std::ops::Range<usize>,
        /// Length of the source buffer in bytes.
        source_bytes: usize,
    },
    /// The target's deterministic parser work limit was reached.
    #[error("tree-sitter parser reached its work limit of {limit} progress checks")]
    ParseWorkLimit {
        /// Maximum number of parser progress checks per source.
        limit: u32,
    },
    /// The concrete syntax tree exceeded the target's safe walk depth.
    #[error("syntax nesting exceeds the supported depth of {limit}")]
    SyntaxDepthLimit {
        /// Maximum concrete tree depth for the recursive AST walk.
        limit: u32,
        /// Source byte offset of the first node beyond the limit.
        byte: usize,
    },
    /// Tree-sitter recovered from a syntax error but left ERROR or
    /// MISSING nodes in the tree, signalling unmatched input.
    #[error("syntax error at byte {byte}: {snippet}")]
    SyntaxError {
        /// Source byte offset of the first error node.
        byte: usize,
        /// Up-to-60-byte text snippet around the error site.
        snippet: String,
    },
}

/// UTF-8 slice of `source` covered by `node`.
fn text<'a>(node: Node<'_>, source: &'a [u8]) -> Result<&'a str, WalkError> {
    let range = node.byte_range();
    let bytes = source
        .get(range.clone())
        .ok_or(WalkError::InvalidSourceRange {
            range,
            source_bytes: source.len(),
        })?;
    std::str::from_utf8(bytes).map_err(|_| WalkError::UnknownNode {
        position: "non-utf8",
        kind: node.kind().to_owned(),
        byte: node.start_byte(),
    })
}

fn source_span(node: Node<'_>) -> Span {
    Span::new(
        u32::try_from(node.start_byte()).unwrap_or(u32::MAX),
        u32::try_from(node.end_byte()).unwrap_or(u32::MAX),
    )
}

#[allow(clippy::elidable_lifetime_names)]
fn named_children<'tree>(node: Node<'tree>) -> Vec<Node<'tree>> {
    let mut out = Vec::with_capacity(node.named_child_count());
    let mut walker = node.walk();
    for child in node.named_children(&mut walker) {
        if !matches!(child.kind(), "line_comment" | "block_comment") {
            out.push(child);
        }
    }
    out
}

#[allow(clippy::elidable_lifetime_names)]
fn child_field<'tree>(node: Node<'tree>, field: &'static str) -> Result<Node<'tree>, WalkError> {
    node.child_by_field_name(field)
        .ok_or_else(|| WalkError::MissingField {
            kind: node.kind().to_owned(),
            field,
        })
}

#[allow(clippy::elidable_lifetime_names)]
fn child_field_optional<'tree>(node: Node<'tree>, field: &str) -> Option<Node<'tree>> {
    node.child_by_field_name(field)
}

#[allow(clippy::elidable_lifetime_names)]
fn children_field<'tree>(node: Node<'tree>, field: &str) -> Vec<Node<'tree>> {
    let mut walker = node.walk();
    node.children_by_field_name(field, &mut walker).collect()
}

fn walk_gis_value(node: Node<'_>, source: &[u8]) -> Result<crate::ast::GisWalkValue, WalkError> {
    let value = if node.kind() == "gis_walk_value" {
        named_children(node)
            .into_iter()
            .next()
            .ok_or_else(|| WalkError::MissingField {
                kind: node.kind().to_owned(),
                field: "scalar or coordinate value",
            })?
    } else {
        node
    };
    let parse_signed = |child: Node<'_>| {
        text(child, source)?
            .parse::<i64>()
            .map_err(|_| WalkError::UnknownNode {
                position: "GIS walk value",
                kind: child.kind().to_owned(),
                byte: child.start_byte(),
            })
    };
    match value.kind() {
        "signed_integer" => parse_signed(value).map(crate::ast::GisWalkValue::Scalar),
        "gis_walk_coordinates" => named_children(value)
            .into_iter()
            .map(parse_signed)
            .collect::<Result<Vec<_>, _>>()
            .map(crate::ast::GisWalkValue::Coordinates),
        other => Err(WalkError::UnknownNode {
            position: "GIS walk value",
            kind: other.to_owned(),
            byte: value.start_byte(),
        }),
    }
}

const PITCH_OFFSETS: [(char, i32); 7] = [
    ('C', 0),
    ('D', 2),
    ('E', 4),
    ('F', 5),
    ('G', 7),
    ('A', 9),
    ('B', 11),
];

fn pitch_to_midi(token: &str) -> Result<i32, WalkError> {
    let mut chars = token.chars();
    let head = chars
        .next()
        .ok_or_else(|| WalkError::InvalidPitch {
            token: token.to_owned(),
        })?
        .to_ascii_uppercase();
    let pitch_class = PITCH_OFFSETS
        .iter()
        .find(|(c, _)| *c == head)
        .map(|(_, v)| *v)
        .ok_or_else(|| WalkError::InvalidPitch {
            token: token.to_owned(),
        })?;
    let mut rest = &token[head.len_utf8()..];
    let mut accidental = 0;
    if let Some(stripped) = rest.strip_prefix('#') {
        accidental = 1;
        rest = stripped;
    } else if let Some(stripped) = rest.strip_prefix('b')
        && stripped
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '-')
    {
        accidental = -1;
        rest = stripped;
    }
    let octave: i32 = if rest.is_empty() {
        4
    } else {
        rest.parse().map_err(|_| WalkError::InvalidPitch {
            token: token.to_owned(),
        })?
    };
    Ok((octave + 1) * 12 + pitch_class + accidental)
}

fn walk_kwarg(node: Node<'_>, source: &[u8]) -> Result<KwArg, WalkError> {
    let key = text(child_field(node, "key")?, source)?.to_owned();
    let value = walk_expr(child_field(node, "value")?, source)?;
    Ok(KwArg { key, value })
}

fn walk_sieve(node: Node<'_>, source: &[u8]) -> Result<Expr, WalkError> {
    let call = |func: &str, args: Vec<Expr>| Expr::Call {
        span: source_span(node),
        func: func.to_owned(),
        args,
        kwargs: Vec::new(),
    };
    match node.kind() {
        "sieve_expr" | "sieve_paren" => walk_sieve(child_field(node, "body")?, source),
        "sieve_union" => Ok(call(
            "sieve_union",
            vec![
                walk_sieve(child_field(node, "left")?, source)?,
                walk_sieve(child_field(node, "right")?, source)?,
            ],
        )),
        "sieve_intersection" => Ok(call(
            "sieve_intersection",
            vec![
                walk_sieve(child_field(node, "left")?, source)?,
                walk_sieve(child_field(node, "right")?, source)?,
            ],
        )),
        "sieve_complement" => Ok(call(
            "sieve_complement",
            vec![walk_sieve(child_field(node, "body")?, source)?],
        )),
        "sieve_class" => {
            let number = |field| -> Result<Expr, WalkError> {
                let child = child_field(node, field)?;
                let value =
                    text(child, source)?
                        .parse::<u64>()
                        .map_err(|_| WalkError::UnknownNode {
                            position: "sieve residue",
                            kind: child.kind().to_owned(),
                            byte: child.start_byte(),
                        })?;
                Ok(Expr::Number {
                    value: value as f64,
                    is_float: false,
                    unit: String::new(),
                })
            };
            Ok(call(
                "sieve_class",
                vec![number("modulus")?, number("shift")?],
            ))
        }
        "sieve_empty" => Ok(call("sieve_empty", Vec::new())),
        "sieve_full" => Ok(call("sieve_full", Vec::new())),
        "identifier" => walk_expr(node, source),
        other => Err(WalkError::UnknownNode {
            position: "sieve expression",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

#[allow(clippy::too_many_lines)]
fn walk_expr(node: Node<'_>, source: &[u8]) -> Result<Expr, WalkError> {
    let kind = node.kind();
    match kind {
        "pipe_expr" => Ok(Expr::Pipe {
            span: source_span(node),
            left: Box::new(walk_expr(child_field(node, "left")?, source)?),
            right: Box::new(walk_expr(child_field(node, "right")?, source)?),
        }),
        "compose_expr" => Ok(Expr::Compose {
            left: Box::new(walk_expr(child_field(node, "left")?, source)?),
            right: Box::new(walk_expr(child_field(node, "right")?, source)?),
        }),
        "stack_expr" => Ok(Expr::Stack {
            left: Box::new(walk_expr(child_field(node, "left")?, source)?),
            right: Box::new(walk_expr(child_field(node, "right")?, source)?),
        }),
        "binop_expr" => {
            let op = text(child_field(node, "op")?, source)?.to_owned();
            Ok(Expr::BinOp {
                op,
                left: Box::new(walk_expr(child_field(node, "left")?, source)?),
                right: Box::new(walk_expr(child_field(node, "right")?, source)?),
            })
        }
        "unary_expr" => {
            let op = text(child_field(node, "op")?, source)?.to_owned();
            Ok(Expr::Unary {
                op,
                operand: Box::new(walk_expr(child_field(node, "operand")?, source)?),
            })
        }
        "call_expr" | "pattern_call_expr" | "labeled_stochastic_call_expr" => {
            let func = text(child_field(node, "func")?, source)?.to_owned();
            let mut args = Vec::new();
            let mut kwargs = Vec::new();
            if let Some(label_node) = child_field_optional(node, "label") {
                args.push(Expr::Symbol {
                    name: text(label_node, source)?.trim_start_matches(':').to_owned(),
                });
            }
            for arg in children_field(node, "args") {
                if !arg.is_named() {
                    continue;
                }
                if arg.kind() == "kwarg" {
                    kwargs.push(walk_kwarg(arg, source)?);
                } else {
                    args.push(walk_expr(arg, source)?);
                }
            }
            Ok(Expr::Call {
                span: source_span(node),
                func,
                args,
                kwargs,
            })
        }
        "pattern_expr" => {
            let args = children_field(node, "bars")
                .into_iter()
                .map(|bar| walk_expr(bar, source))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Expr::Call {
                span: source_span(node),
                func: "pattern".to_owned(),
                args,
                kwargs: Vec::new(),
            })
        }
        "field_expr" => Ok(Expr::FieldAccess {
            obj: Box::new(walk_expr(child_field(node, "object")?, source)?),
            field_name: text(child_field(node, "field")?, source)?.to_owned(),
        }),
        "index_expr" => Ok(Expr::Index {
            obj: Box::new(walk_expr(child_field(node, "object")?, source)?),
            index: Box::new(walk_expr(child_field(node, "index")?, source)?),
        }),
        "paren_expr" => {
            let inner =
                named_children(node)
                    .into_iter()
                    .next()
                    .ok_or_else(|| WalkError::MissingField {
                        kind: kind.to_owned(),
                        field: "<inner>",
                    })?;
            walk_expr(inner, source)
        }
        "list_expr" => {
            let items = named_children(node)
                .into_iter()
                .map(|c| walk_expr(c, source))
                .collect::<Result<_, _>>()?;
            Ok(Expr::ListExpr { items })
        }
        "tuple_expr" => {
            let items = named_children(node)
                .into_iter()
                .map(|c| walk_expr(c, source))
                .collect::<Result<_, _>>()?;
            Ok(Expr::TupleExpr { items })
        }
        "mini_string" => {
            let raw = text(node, source)?;
            let inner = raw
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(raw)
                .to_owned();
            Ok(Expr::MiniString { source: inner })
        }
        // Keep the common recursive cases off the larger frame needed by
        // the extended forms, especially for long chains on WebAssembly.
        _ => walk_extended_expr(node, source),
    }
}

#[allow(clippy::too_many_lines)]
fn walk_extended_expr(node: Node<'_>, source: &[u8]) -> Result<Expr, WalkError> {
    let kind = node.kind();
    match kind {
        "solve_expr" => {
            let slots_node = child_field(node, "slots")?;
            let slots =
                text(slots_node, source)?
                    .parse::<u32>()
                    .map_err(|_| WalkError::UnknownNode {
                        position: "solve slots",
                        kind: slots_node.kind().to_owned(),
                        byte: slots_node.start_byte(),
                    })?;
            let hole_node = child_field(node, "hole")?;
            let raw_hole = text(hole_node, source)?;
            let hole = match raw_hole
                .strip_prefix('\'')
                .and_then(|value| value.strip_suffix('\''))
                .unwrap_or(raw_hole)
            {
                "?" => SolveHole::Pitch,
                "?d" => SolveHole::Degree,
                _ => {
                    return Err(WalkError::UnknownNode {
                        position: "solve hole",
                        kind: raw_hole.to_owned(),
                        byte: hole_node.start_byte(),
                    });
                }
            };
            let constraints = named_children(child_field(node, "constraints")?)
                .into_iter()
                .map(|child| text(child, source).map(str::to_owned))
                .collect::<Result<Vec<_>, _>>()?;
            let plan = text(child_field(node, "plan")?, source)?.to_owned();
            let seed_node = child_field(node, "seed")?;
            let seed =
                text(seed_node, source)?
                    .parse::<u64>()
                    .map_err(|_| WalkError::UnknownNode {
                        position: "solve seed",
                        kind: seed_node.kind().to_owned(),
                        byte: seed_node.start_byte(),
                    })?;
            let objective = match (
                child_field_optional(node, "objective"),
                child_field_optional(node, "optimizer"),
            ) {
                (None, None) => None,
                (Some(objective), Some(optimizer)) => Some(Box::new(ObjectiveSolveSpec {
                    objective: walk_solve_objective(objective, source)?,
                    optimizer: walk_solve_optimizer(optimizer, source)?,
                })),
                _ => {
                    return Err(WalkError::MissingField {
                        kind: "solve_expr".to_owned(),
                        field: "paired minimize / optimize with clause",
                    });
                }
            };
            let live = child_field_optional(node, "live_horizon")
                .map(|horizon| {
                    text(horizon, source)?
                        .parse::<u32>()
                        .map(|horizon_bars| crate::ast::SolveLiveSpec { horizon_bars })
                        .map_err(|_| WalkError::UnknownNode {
                            position: "solve live horizon",
                            kind: horizon.kind().to_owned(),
                            byte: horizon.start_byte(),
                        })
                })
                .transpose()?;
            Ok(Expr::Solve {
                slots,
                hole,
                constraints,
                plan,
                seed,
                objective,
                live,
            })
        }
        "steer_expr" => {
            let voice_node = child_field(node, "voice")?;
            let voice = text(voice_node, source)?.to_owned();
            let constraint = child_field(node, "constraint")?;
            let maximum_node = child_field(constraint, "maximum")?;
            let maximum =
                text(maximum_node, source)?
                    .parse::<u32>()
                    .map_err(|_| WalkError::UnknownNode {
                        position: "steer max_pitch",
                        kind: maximum_node.kind().to_owned(),
                        byte: maximum_node.start_byte(),
                    })?;
            Ok(Expr::Call {
                span: Span::new(node.start_byte() as u32, node.end_byte() as u32),
                func: "steer".to_owned(),
                args: vec![
                    Expr::Identifier {
                        span: Span::new(
                            voice_node.start_byte() as u32,
                            voice_node.end_byte() as u32,
                        ),
                        name: voice,
                    },
                    Expr::Call {
                        span: Span::new(
                            constraint.start_byte() as u32,
                            constraint.end_byte() as u32,
                        ),
                        func: "max_pitch".to_owned(),
                        args: vec![Expr::Number {
                            value: f64::from(maximum),
                            is_float: false,
                            unit: String::new(),
                        }],
                        kwargs: Vec::new(),
                    },
                ],
                kwargs: Vec::new(),
            })
        }
        "gis_walk_expr" => {
            let parse_signed = |child: Node<'_>, position: &'static str| {
                text(child, source)?
                    .parse::<i64>()
                    .map_err(|_| WalkError::UnknownNode {
                        position,
                        kind: child.kind().to_owned(),
                        byte: child.start_byte(),
                    })
            };
            let name = text(child_field(node, "walk_name")?, source)?.to_owned();
            let space = text(child_field(node, "walk_space")?, source)?
                .trim_start_matches(':')
                .to_owned();
            let start = walk_gis_value(child_field(node, "walk_start")?, source)?;
            let steps = children_field(node, "walk_steps")
                .into_iter()
                .map(|entry| {
                    let step = walk_gis_value(child_field(entry, "step")?, source)?;
                    let weight_node = child_field(entry, "weight")?;
                    let weight = text(weight_node, source)?.parse::<u64>().map_err(|_| {
                        WalkError::UnknownNode {
                            position: "GIS walk weight",
                            kind: weight_node.kind().to_owned(),
                            byte: weight_node.start_byte(),
                        }
                    })?;
                    Ok((step, weight))
                })
                .collect::<Result<Vec<_>, WalkError>>()?;
            let boundary = match (
                child_field_optional(node, "walk_lower"),
                child_field_optional(node, "walk_upper"),
                child_field_optional(node, "walk_boundary"),
            ) {
                (None, None, None) => None,
                (Some(lower), Some(upper), Some(kind)) => Some(crate::ast::GisWalkBoundary {
                    lower: parse_signed(lower, "GIS walk lower bound")?,
                    upper: parse_signed(upper, "GIS walk upper bound")?,
                    kind: match text(kind, source)? {
                        "reflect" => crate::ast::GisWalkBoundaryKind::Reflect,
                        "clamp" => crate::ast::GisWalkBoundaryKind::Clamp,
                        other => {
                            return Err(WalkError::UnknownNode {
                                position: "GIS walk boundary",
                                kind: other.to_owned(),
                                byte: kind.start_byte(),
                            });
                        }
                    },
                }),
                _ => {
                    return Err(WalkError::MissingField {
                        kind: "gis_walk_expr".to_owned(),
                        field: "complete bounds clause",
                    });
                }
            };
            let numerator_node = child_field(node, "walk_every_numerator")?;
            let denominator_node = child_field(node, "walk_every_denominator")?;
            let numerator = text(numerator_node, source)?.parse::<u32>().map_err(|_| {
                WalkError::UnknownNode {
                    position: "GIS walk duration numerator",
                    kind: numerator_node.kind().to_owned(),
                    byte: numerator_node.start_byte(),
                }
            })?;
            let denominator = text(denominator_node, source)?
                .parse::<u32>()
                .map_err(|_| WalkError::UnknownNode {
                    position: "GIS walk duration denominator",
                    kind: denominator_node.kind().to_owned(),
                    byte: denominator_node.start_byte(),
                })?;
            Ok(Expr::GisWalk {
                name,
                space,
                start,
                steps,
                boundary,
                every: (numerator, denominator),
            })
        }
        "solve_chain_expr" => {
            let levels = children_field(node, "levels")
                .into_iter()
                .map(|level| walk_solve_chain_level(level, source))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Expr::SolveChain { levels })
        }
        "string" => {
            let raw = text(node, source)?;
            let inner = raw
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .unwrap_or(raw)
                .to_owned();
            Ok(Expr::StringLit { value: inner })
        }
        "number_atom" => {
            let value_node = child_field(node, "value")?;
            let raw = text(value_node, source)?;
            let value: f64 = raw.parse().map_err(|_| WalkError::UnknownNode {
                position: "number_atom",
                kind: value_node.kind().to_owned(),
                byte: value_node.start_byte(),
            })?;
            let unit = child_field_optional(node, "unit")
                .map(|n| text(n, source).map(str::to_owned))
                .transpose()?
                .unwrap_or_default();
            Ok(Expr::Number {
                value,
                is_float: value_node.kind() == "float",
                unit,
            })
        }
        "fraction" => {
            let nums: Vec<i64> = named_children(node)
                .iter()
                .map(|c| {
                    text(*c, source).and_then(|t| {
                        t.parse().map_err(|_| WalkError::UnknownNode {
                            position: "fraction",
                            kind: c.kind().to_owned(),
                            byte: c.start_byte(),
                        })
                    })
                })
                .collect::<Result<_, _>>()?;
            if nums.len() < 2 {
                return Err(WalkError::MissingField {
                    kind: "fraction".to_owned(),
                    field: "denominator",
                });
            }
            Ok(Expr::Fraction {
                numerator: nums[0],
                denominator: nums[1],
            })
        }
        "additive_meter" => {
            let groups = children_field(node, "group")
                .into_iter()
                .map(|child| {
                    text(child, source).and_then(|raw| {
                        raw.parse::<i64>().map_err(|_| WalkError::UnknownNode {
                            position: "additive_meter",
                            kind: child.kind().to_owned(),
                            byte: child.start_byte(),
                        })
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let denominator = text(child_field(node, "denominator")?, source)?
                .parse::<i64>()
                .map_err(|_| WalkError::UnknownNode {
                    position: "additive_meter",
                    kind: "denominator".to_owned(),
                    byte: node.start_byte(),
                })?;
            let mut groups = groups.into_iter();
            let first = groups.next().ok_or_else(|| WalkError::MissingField {
                kind: "additive_meter".to_owned(),
                field: "group",
            })?;
            let numerator = groups.fold(
                Expr::Number {
                    value: first as f64,
                    is_float: false,
                    unit: String::new(),
                },
                |left, group| Expr::BinOp {
                    op: "+".to_owned(),
                    left: Box::new(left),
                    right: Box::new(Expr::Number {
                        value: group as f64,
                        is_float: false,
                        unit: String::new(),
                    }),
                },
            );
            Ok(Expr::BinOp {
                op: "/".to_owned(),
                left: Box::new(numerator),
                right: Box::new(Expr::Number {
                    value: denominator as f64,
                    is_float: false,
                    unit: String::new(),
                }),
            })
        }
        "pitch_atom" => {
            let raw = text(node, source)?.to_owned();
            let midi = pitch_to_midi(&raw)?;
            Ok(Expr::PitchAtom {
                midi,
                original: raw,
            })
        }
        "symbol" => {
            let raw = text(node, source)?;
            Ok(Expr::Symbol {
                name: raw.trim_start_matches(':').to_owned(),
            })
        }
        "identifier" => Ok(Expr::Identifier {
            span: source_span(node),
            name: text(node, source)?.to_owned(),
        }),
        "qualified_ident" => {
            let parts: Vec<String> = named_children(node)
                .into_iter()
                .filter(|c| c.kind() == "identifier")
                .map(|c| text(c, source).map(str::to_owned))
                .collect::<Result<_, _>>()?;
            Ok(Expr::QualifiedIdent {
                span: source_span(node),
                parts,
            })
        }
        "if_expr" => Ok(Expr::If {
            cond: Box::new(walk_expr(child_field(node, "cond")?, source)?),
            then: Box::new(walk_expr(child_field(node, "then")?, source)?),
            otherwise: Box::new(walk_expr(child_field(node, "else")?, source)?),
        }),
        "let_expr" => Ok(Expr::Let {
            name: text(child_field(node, "name")?, source)?.to_owned(),
            value: Box::new(walk_expr(child_field(node, "value")?, source)?),
            body: Box::new(walk_expr(child_field(node, "body")?, source)?),
        }),
        "destructure_expr" => Ok(Expr::Destructure {
            span: source_span(node),
            pat: walk_pattern(child_field(node, "pat")?, source)?,
            value: Box::new(walk_expr(child_field(node, "value")?, source)?),
            body: Box::new(walk_expr(child_field(node, "body")?, source)?),
        }),
        "instance_expr" => {
            let mut body = walk_expr(child_field(node, "body")?, source)?;
            for binding in children_field(node, "bindings").into_iter().rev() {
                body = Expr::Let {
                    name: text(child_field(binding, "name")?, source)?.to_owned(),
                    value: Box::new(walk_expr(child_field(binding, "value")?, source)?),
                    body: Box::new(body),
                };
            }
            Ok(Expr::WithInstance {
                span: source_span(node),
                name: text(child_field(node, "name")?, source)?.to_owned(),
                interface: text(child_field(node, "interface")?, source)?.to_owned(),
                body: Box::new(body),
            })
        }
        "lambda_expr" => Ok(Expr::Lambda {
            span: source_span(node),
            params: children_field(node, "params")
                .into_iter()
                .filter(Node::is_named)
                .map(|param| walk_value_param(param, source))
                .collect::<Result<_, _>>()?,
            body: Box::new(walk_expr(child_field(node, "body")?, source)?),
        }),
        "invoke_expr" => Ok(Expr::Invoke {
            span: source_span(node),
            callee: Box::new(walk_expr(child_field(node, "callee")?, source)?),
            args: children_field(node, "args")
                .into_iter()
                .filter(Node::is_named)
                .map(|arg| walk_expr(arg, source))
                .collect::<Result<_, _>>()?,
        }),
        "variant_expr" => Ok(Expr::Variant {
            span: source_span(node),
            label: text(child_field(node, "label")?, source)?
                .trim_start_matches(':')
                .to_owned(),
            payload: child_field_optional(node, "payload")
                .map(|payload| walk_expr(payload, source).map(Box::new))
                .transpose()?,
        }),
        "match_expr" => {
            let scrutinee = Box::new(walk_expr(child_field(node, "scrutinee")?, source)?);
            let cases = named_children(node)
                .into_iter()
                .filter(|c| c.kind() == "match_case")
                .map(|c| walk_match_case(c, source))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Expr::Match { scrutinee, cases })
        }
        "do_expr" => {
            let body = named_children(node)
                .into_iter()
                .map(|c| walk_do_stmt(c, source))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Expr::Do { body })
        }
        "quote_expr" => {
            let ref_node = child_field(node, "ref")?;
            let path = qualified_path(ref_node, source)?;
            Ok(Expr::Quote {
                path,
                transform: Box::new(walk_expr(child_field(node, "transform")?, source)?),
            })
        }
        "at_expr" => {
            let inner = Box::new(walk_expr(child_field(node, "expr")?, source)?);
            // The `range` field is a hidden zoom-selector; the
            // selector head + named subfields appear directly on the
            // at_expr node, so reuse walk_zoom_selector against the
            // parent.
            let range = walk_zoom_selector(node, source)?;
            Ok(Expr::At { inner, range })
        }
        "perform_expr" => {
            let op = text(child_field(node, "op")?, source)?.to_owned();
            let args = children_field(node, "args")
                .into_iter()
                .filter(Node::is_named)
                .map(|c| walk_expr(c, source))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Expr::Perform { op, args })
        }
        "branch_expr" => {
            let tag_raw = text(child_field(node, "tag")?, source)?;
            let tag = tag_raw.trim_start_matches(':').to_owned();
            Ok(Expr::Branch {
                tag,
                body: Box::new(walk_expr(child_field(node, "body")?, source)?),
            })
        }
        "commit_expr" => {
            let tag_raw = text(child_field(node, "tag")?, source)?;
            Ok(Expr::Commit {
                tag: tag_raw.trim_start_matches(':').to_owned(),
            })
        }
        "arc_expr" => {
            let items_node = child_field(node, "items")?;
            let items = named_children(items_node)
                .into_iter()
                .map(|c| walk_expr(c, source))
                .collect::<Result<_, _>>()?;
            let curve_raw = text(child_field(node, "curve")?, source)?;
            Ok(Expr::Arc {
                items,
                curve: curve_raw.trim_start_matches(':').to_owned(),
            })
        }
        "automate_expr" => {
            let curve_raw = text(child_field(node, "curve")?, source)?;
            let from = Box::new(walk_expr(child_field(node, "from")?, source)?);
            let to = Box::new(walk_expr(child_field(node, "to")?, source)?);
            let span = Box::new(walk_expr(child_field(node, "span")?, source)?);
            let unit = text(child_field(node, "unit")?, source)?.to_owned();
            Ok(Expr::Automate {
                curve: curve_raw.trim_start_matches(':').to_owned(),
                from,
                to,
                span,
                unit,
            })
        }
        "loop_expr" => {
            let body = Box::new(walk_expr(child_field(node, "body")?, source)?);
            Ok(Expr::LoopForever { body })
        }
        "cycle_expr" => {
            let body = Box::new(walk_expr(child_field(node, "body")?, source)?);
            Ok(Expr::Cycle { body })
        }
        "weighted_choice_expr" => {
            let items_node = child_field(node, "items")?;
            let items = named_children(items_node)
                .into_iter()
                .map(|c| walk_expr(c, source))
                .collect::<Result<_, _>>()?;
            let label = child_field_optional(node, "label")
                .map(|label| text(label, source).map(|raw| raw.trim_start_matches(':').to_owned()))
                .transpose()?;
            Ok(Expr::WeightedChoice {
                span: source_span(node),
                label,
                items,
            })
        }
        "dist_expr" => {
            let args = named_children(node)
                .into_iter()
                .filter(|child| child.kind() == "dist_entry")
                .map(|entry| {
                    let value_node = child_field(entry, "value")?;
                    let weight_node = child_field(entry, "weight")?;
                    let value = text(value_node, source)?.parse::<i64>().map_err(|_| {
                        WalkError::UnknownNode {
                            position: "distribution value",
                            kind: value_node.kind().to_owned(),
                            byte: value_node.start_byte(),
                        }
                    })?;
                    let weight = text(weight_node, source)?.parse::<u64>().map_err(|_| {
                        WalkError::UnknownNode {
                            position: "distribution weight",
                            kind: weight_node.kind().to_owned(),
                            byte: weight_node.start_byte(),
                        }
                    })?;
                    Ok(Expr::TupleExpr {
                        items: vec![
                            Expr::Number {
                                value: weight as f64,
                                is_float: false,
                                unit: String::new(),
                            },
                            Expr::Number {
                                value: value as f64,
                                is_float: false,
                                unit: String::new(),
                            },
                        ],
                    })
                })
                .collect::<Result<Vec<_>, WalkError>>()?;
            Ok(Expr::Call {
                span: source_span(node),
                func: "dist".to_owned(),
                args,
                kwargs: Vec::new(),
            })
        }
        "mix_expr" => Ok(Expr::Call {
            span: source_span(node),
            func: "mix".to_owned(),
            args: vec![walk_expr(child_field(node, "parts")?, source)?],
            kwargs: Vec::new(),
        }),
        "condition_expr" => {
            let predicate_node = child_field(node, "predicate")?;
            let predicate = if predicate_node.kind() == "symbol" {
                Expr::Symbol {
                    name: text(predicate_node, source)?
                        .trim_start_matches(':')
                        .to_owned(),
                }
            } else if predicate_node.kind() == "identifier" {
                walk_expr(predicate_node, source)?
            } else {
                walk_sieve(predicate_node, source)?
            };
            Ok(Expr::Call {
                span: source_span(node),
                func: "condition".to_owned(),
                args: vec![walk_expr(child_field(node, "dist")?, source)?, predicate],
                kwargs: Vec::new(),
            })
        }
        "sieve_expr" => walk_sieve(node, source),
        "sieve_rhythm_expr" => Ok(Expr::Call {
            span: source_span(node),
            func: "sieve_rhythm".to_owned(),
            args: vec![
                walk_sieve(child_field(node, "sieve")?, source)?,
                walk_expr(child_field(node, "unit")?, source)?,
            ],
            kwargs: Vec::new(),
        }),
        "sieve_field_expr" => Ok(Expr::Call {
            span: source_span(node),
            func: "sieve_field".to_owned(),
            args: vec![
                walk_sieve(child_field(node, "sieve")?, source)?,
                walk_expr(child_field(node, "carrier")?, source)?,
            ],
            kwargs: Vec::new(),
        }),
        "temper_expr" => Ok(Expr::Call {
            span: source_span(node),
            func: "temper".to_owned(),
            args: vec![
                walk_expr(child_field(node, "dist")?, source)?,
                walk_expr(child_field(node, "beta")?, source)?,
            ],
            kwargs: Vec::new(),
        }),
        "draw_expr" => Ok(Expr::Call {
            span: source_span(node),
            func: "draw".to_owned(),
            args: vec![walk_expr(child_field(node, "dist")?, source)?],
            kwargs: Vec::new(),
        }),
        "unfold_markov_expr" => {
            let chain_node = child_field(node, "chain")?;
            let steps_node = child_field(node, "steps")?;
            let steps =
                text(steps_node, source)?
                    .parse::<u64>()
                    .map_err(|_| WalkError::UnknownNode {
                        position: "markov unfold steps",
                        kind: steps_node.kind().to_owned(),
                        byte: steps_node.start_byte(),
                    })?;
            Ok(Expr::Call {
                span: source_span(node),
                func: "markov_unfold".to_owned(),
                args: vec![
                    Expr::Identifier {
                        span: source_span(chain_node),
                        name: text(chain_node, source)?.to_owned(),
                    },
                    walk_expr(child_field(node, "init")?, source)?,
                    Expr::Number {
                        value: steps as f64,
                        is_float: false,
                        unit: String::new(),
                    },
                ],
                kwargs: Vec::new(),
            })
        }
        "stream_markov_expr" => {
            let chain_node = child_field(node, "chain")?;
            let mut args = vec![Expr::Identifier {
                span: source_span(chain_node),
                name: text(chain_node, source)?.to_owned(),
            }];
            if let Some(init) = child_field_optional(node, "init") {
                args.push(walk_expr(init, source)?);
            }
            Ok(Expr::Call {
                span: source_span(node),
                func: "markov_stream".to_owned(),
                args,
                kwargs: Vec::new(),
            })
        }
        "seed_expr" => {
            let label = text(child_field(node, "label")?, source)?
                .trim_start_matches(':')
                .to_owned();
            Ok(Expr::Seed {
                label,
                body: Box::new(walk_expr(child_field(node, "body")?, source)?),
            })
        }
        "hole_expr" => Ok(Expr::Hole {
            span: source_span(node),
            name: text(child_field(node, "name")?, source)?.to_owned(),
            annotation: child_field_optional(node, "annotation")
                .map(|annotation| walk_type_expr(annotation, source))
                .transpose()?,
        }),
        "record_expr" => {
            let name = child_field_optional(node, "name")
                .map(|name| qualified_path(name, source))
                .transpose()?
                .unwrap_or_default();
            let fields = children_field(node, "fields")
                .into_iter()
                .filter(|c| c.kind() == "kwarg")
                .map(|c| walk_kwarg(c, source))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Expr::RecordExpr {
                span: source_span(node),
                name,
                fields,
            })
        }
        other => Err(WalkError::UnknownNode {
            position: "expression",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_solve_objective(node: Node<'_>, source: &[u8]) -> Result<ParsedObjective, WalkError> {
    let terms = children_field(node, "terms")
        .into_iter()
        .map(|term| {
            let weight_node = child_field(term, "weight")?;
            let weight =
                text(weight_node, source)?
                    .parse::<f64>()
                    .map_err(|_| WalkError::UnknownNode {
                        position: "solve objective weight",
                        kind: weight_node.kind().to_owned(),
                        byte: weight_node.start_byte(),
                    })?;
            if let Some(left) = child_field_optional(term, "left_voice") {
                return Ok(ParsedObjectiveTerm::interaction_recipe(
                    text(left, source)?,
                    text(child_field(term, "right_voice")?, source)?,
                    text(child_field(term, "recipe")?, source)?.trim_matches('\''),
                    weight,
                ));
            }
            let voice = text(child_field(term, "contour_voice")?, source)?;
            let target = named_children(child_field(term, "target")?)
                .into_iter()
                .map(|coordinate| {
                    text(coordinate, source)?
                        .parse::<f64>()
                        .map_err(|_| WalkError::UnknownNode {
                            position: "solve contour target",
                            kind: coordinate.kind().to_owned(),
                            byte: coordinate.start_byte(),
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ParsedObjectiveTerm::contour_target(voice, target, weight))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ParsedObjective::new("dsl_objective", terms))
}

fn walk_solve_optimizer(node: Node<'_>, source: &[u8]) -> Result<ParsedOptimizer, WalkError> {
    let kind = text(child_field(node, "kind")?, source)?;
    let mut arguments = std::collections::BTreeMap::<String, String>::new();
    for argument in named_children(node)
        .into_iter()
        .filter(|child| child.kind() == "solve_optimizer_arg")
    {
        arguments.insert(
            text(child_field(argument, "key")?, source)?.to_owned(),
            text(child_field(argument, "value")?, source)?.to_owned(),
        );
    }
    let u64_arg = |name: &str| -> Result<Option<u64>, WalkError> {
        arguments
            .get(name)
            .map(|value| {
                value.parse::<u64>().map_err(|_| WalkError::UnknownNode {
                    position: "solve optimizer integer",
                    kind: name.to_owned(),
                    byte: node.start_byte(),
                })
            })
            .transpose()
    };
    let u32_arg = |name: &str| -> Result<Option<u32>, WalkError> {
        u64_arg(name)?
            .map(u32::try_from)
            .transpose()
            .map_err(|_| WalkError::UnknownNode {
                position: "solve optimizer u32",
                kind: name.to_owned(),
                byte: node.start_byte(),
            })
    };
    let f64_arg = |name: &str| -> Result<Option<f64>, WalkError> {
        arguments
            .get(name)
            .map(|value| {
                value.parse::<f64>().map_err(|_| WalkError::UnknownNode {
                    position: "solve optimizer number",
                    kind: name.to_owned(),
                    byte: node.start_byte(),
                })
            })
            .transpose()
    };
    let seed = || {
        u64_arg("seed")?.ok_or_else(|| WalkError::MissingField {
            kind: format!("solve optimizer `{kind}`"),
            field: "seed",
        })
    };
    match kind {
        "branch_bound" | "branch_and_bound" => Ok(ParsedOptimizer::BranchBound),
        "min_conflicts" => Ok(ParsedOptimizer::MinConflicts {
            seed: seed()?,
            max_iters: u32_arg("max_iters")?,
        }),
        "anneal" => Ok(ParsedOptimizer::Anneal {
            seed: seed()?,
            initial_temperature: f64_arg("initial_temperature")?,
            cooling_rate: f64_arg("cooling_rate")?,
            iterations: u32_arg("iterations")?,
        }),
        "rejection" => Ok(ParsedOptimizer::Rejection {
            seed: seed()?,
            tolerance: f64_arg("tolerance")?,
            max_draws: u32_arg("max_draws")?,
        }),
        _ => Err(WalkError::UnknownNode {
            position: "solve optimizer",
            kind: kind.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_solve_hole(node: Node<'_>, source: &[u8]) -> Result<SolveHole, WalkError> {
    let raw = text(node, source)?;
    match raw
        .strip_prefix('\'')
        .and_then(|value| value.strip_suffix('\''))
        .unwrap_or(raw)
    {
        "?" => Ok(SolveHole::Pitch),
        "?d" => Ok(SolveHole::Degree),
        _ => Err(WalkError::UnknownNode {
            position: "solve hole",
            kind: raw.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_solve_chain_level(node: Node<'_>, source: &[u8]) -> Result<SolveChainLevel, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let template_node = child_field(node, "template")?;
    let template = match template_node.kind() {
        "solve_chain_slots" => {
            let slots_node = child_field(template_node, "slots")?;
            let slots =
                text(slots_node, source)?
                    .parse::<u32>()
                    .map_err(|_| WalkError::UnknownNode {
                        position: "solve chain slots",
                        kind: slots_node.kind().to_owned(),
                        byte: slots_node.start_byte(),
                    })?;
            SolveChainTemplate::Slots {
                slots,
                hole: walk_solve_hole(child_field(template_node, "hole")?, source)?,
            }
        }
        "solve_chain_elaborate" => {
            let start_node = child_field(template_node, "arity_start")?;
            let end_node = child_field(template_node, "arity_end")?;
            let parse_arity = |arity: Node<'_>| {
                text(arity, source)?
                    .parse::<u16>()
                    .map_err(|_| WalkError::UnknownNode {
                        position: "solve chain arity",
                        kind: arity.kind().to_owned(),
                        byte: arity.start_byte(),
                    })
            };
            SolveChainTemplate::ElaborateEach {
                arity_start: parse_arity(start_node)?,
                arity_end: parse_arity(end_node)?,
            }
        }
        _ => {
            return Err(WalkError::UnknownNode {
                position: "solve chain template",
                kind: template_node.kind().to_owned(),
                byte: template_node.start_byte(),
            });
        }
    };
    let constraints = named_children(child_field(node, "constraints")?)
        .into_iter()
        .map(|constraint| {
            text(constraint, source)
                .map(|spelling| spelling.chars().filter(|ch| !ch.is_whitespace()).collect())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let plan = text(child_field(node, "plan")?, source)?.to_owned();
    Ok(SolveChainLevel {
        name,
        template,
        constraints,
        plan,
    })
}

fn qualified_path(node: Node<'_>, source: &[u8]) -> Result<Vec<String>, WalkError> {
    if node.kind() == "identifier" {
        Ok(vec![text(node, source)?.to_owned()])
    } else {
        Ok(named_children(node)
            .into_iter()
            .filter(|c| c.kind() == "identifier")
            .map(|c| text(c, source).map(str::to_owned))
            .collect::<Result<_, _>>()?)
    }
}

fn walk_match_case(node: Node<'_>, source: &[u8]) -> Result<MatchCase, WalkError> {
    let pat_node = child_field(node, "pat")?;
    let pat = walk_pattern(pat_node, source)?;
    let guard = node
        .child_by_field_name("guard")
        .map(|guard| walk_expr(child_field(guard, "condition")?, source))
        .transpose()?;
    let body = walk_expr(child_field(node, "body")?, source)?;
    Ok(MatchCase { pat, guard, body })
}

fn walk_pattern(node: Node<'_>, source: &[u8]) -> Result<MatchPattern, WalkError> {
    match node.kind() {
        "record_pattern" => Ok(MatchPattern::Record {
            fields: children_field(node, "fields")
                .into_iter()
                .filter(Node::is_named)
                .map(|field| {
                    let name = text(child_field(field, "name")?, source)?.to_owned();
                    let pat = child_field_optional(field, "pat").map_or_else(
                        || Ok(MatchPattern::Identifier { name: name.clone() }),
                        |pattern| walk_pattern(pattern, source),
                    )?;
                    Ok(crate::ast::PatternField { name, pat })
                })
                .collect::<Result<_, WalkError>>()?,
        }),
        "tuple_pattern" => Ok(MatchPattern::Tuple {
            items: children_field(node, "items")
                .into_iter()
                .filter(|item| item.kind() != ",")
                .map(|item| walk_pattern(item, source))
                .collect::<Result<_, _>>()?,
        }),
        "variant_pattern" => Ok(MatchPattern::Variant {
            label: text(child_field(node, "label")?, source)?
                .trim_start_matches(':')
                .to_owned(),
            payload: Box::new(walk_pattern(child_field(node, "payload")?, source)?),
        }),
        "identifier" => Ok(MatchPattern::Identifier {
            name: text(node, source)?.to_owned(),
        }),
        "symbol" => Ok(MatchPattern::Symbol {
            name: text(node, source)?.trim_start_matches(':').to_owned(),
        }),
        "integer" => Ok(MatchPattern::Integer {
            value: text(node, source)?
                .parse()
                .map_err(|_| WalkError::UnknownNode {
                    position: "match pattern",
                    kind: node.kind().to_owned(),
                    byte: node.start_byte(),
                })?,
        }),
        "string" => {
            let raw = text(node, source)?;
            Ok(MatchPattern::StringLit {
                value: raw
                    .strip_prefix('\'')
                    .and_then(|r| r.strip_suffix('\''))
                    .unwrap_or(raw)
                    .to_owned(),
            })
        }
        "_" => Ok(MatchPattern::Wildcard),
        other => Err(WalkError::UnknownNode {
            position: "match pattern",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_do_stmt(node: Node<'_>, source: &[u8]) -> Result<DoStmt, WalkError> {
    // `_do_stmt` is a hidden choice; named-children on the parent
    // are the actual values. We disambiguate by looking for the
    // grammar's identifying keyword field name.
    if let Some(name_node) = node.child_by_field_name("name")
        && let Some(value_node) = node.child_by_field_name("value")
    {
        // Could be either `let name = value` or `yield value`;
        // the `let` form is the only one with a name field.
        return Ok(DoStmt::Let {
            name: text(name_node, source)?.to_owned(),
            value: walk_expr(value_node, source)?,
        });
    }
    if let Some(value_node) = node.child_by_field_name("value") {
        // `yield value`.
        return Ok(DoStmt::Yield {
            value: walk_expr(value_node, source)?,
        });
    }
    // Bare expression executed for its effect.
    Ok(DoStmt::Expr {
        value: walk_expr(node, source)?,
    })
}

fn parse_numeric_literal(node: Node<'_>, source: &[u8]) -> Result<f64, WalkError> {
    let raw = text(node, source)?;
    raw.parse::<f64>().map_err(|_| WalkError::UnknownNode {
        position: "numeric_literal",
        kind: node.kind().to_owned(),
        byte: node.start_byte(),
    })
}

fn parse_curve_string(node: Node<'_>, source: &[u8]) -> Result<TempoCurve, WalkError> {
    let raw = text(node, source)?;
    let body = strip_quotes(raw);
    TempoCurve::from_token(body).ok_or_else(|| WalkError::UnknownNode {
        position: "tempo_curve",
        kind: body.to_owned(),
        byte: node.start_byte(),
    })
}

fn walk_tempo_event(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    // Two grammar shapes share this rule. We discriminate by which
    // fields are present:
    //   * `at_bar` + (`set_bpm` | `ramp_target`)         -> `tempo at bar N ...`
    //   * `ramp_from` + `ramp_target` + `ramp_over_bars` -> `@tempo from ... to ... over ...`
    let curve_node = child_field_optional(node, "ramp_curve");
    let curve = match curve_node {
        Some(n) => parse_curve_string(n, source)?,
        None => TempoCurve::Linear,
    };

    if let Some(at_bar_node) = child_field_optional(node, "at_bar") {
        let at_bar = parse_numeric_literal(at_bar_node, source)?;
        if let Some(set_node) = child_field_optional(node, "set_bpm") {
            let bpm = parse_numeric_literal(set_node, source)?;
            return Ok(Stmt::TempoEvent {
                span: source_span(node),
                at_bar,
                kind: TempoKind::Set { bpm },
            });
        }
        // `ramp to TARGET over BARS bars [curve C]` form.
        let target = parse_numeric_literal(child_field(node, "ramp_target")?, source)?;
        let over_bars = parse_numeric_literal(child_field(node, "ramp_over_bars")?, source)?;
        return Ok(Stmt::TempoEvent {
            span: source_span(node),
            at_bar,
            kind: TempoKind::Ramp {
                from_bpm: None,
                target_bpm: target,
                over_bars,
                curve,
            },
        });
    }

    // `@tempo from FROM to TARGET over BARS bars [curve C]` form.
    // Stored as a single `TempoEvent { at_bar: 0.0, Ramp { from_bpm: Some(FROM), ... } }`;
    // the schedule layer materialises this into two TempoMap points
    // (a Set at the head followed by a ramp segment).
    let from = parse_numeric_literal(child_field(node, "ramp_from")?, source)?;
    let target = parse_numeric_literal(child_field(node, "ramp_target")?, source)?;
    let over_bars = parse_numeric_literal(child_field(node, "ramp_over_bars")?, source)?;
    Ok(Stmt::TempoEvent {
        span: source_span(node),
        at_bar: 0.0,
        kind: TempoKind::Ramp {
            from_bpm: Some(from),
            target_bpm: target,
            over_bars,
            curve,
        },
    })
}

fn walk_directive(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    Ok(Stmt::Directive {
        span: source_span(node),
        name: text(child_field(node, "name")?, source)?.to_owned(),
        value: walk_expr(child_field(node, "value")?, source)?,
    })
}

fn walk_theory(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    Ok(Stmt::TheoryDecl {
        span: source_span(node),
        axis: text(child_field(node, "axis")?, source)?.to_owned(),
        value: walk_expr(child_field(node, "value")?, source)?,
    })
}

fn walk_attr(node: Node<'_>, source: &[u8]) -> Result<AttrEntry, WalkError> {
    let key = text(child_field(node, "key")?, source)?.to_owned();
    let val_node = child_field(node, "value")?;
    let raw = text(val_node, source)?;
    let value = match val_node.kind() {
        "integer" => AttrValue::Integer(raw.parse().map_err(|_| WalkError::UnknownNode {
            position: "attr_entry",
            kind: val_node.kind().to_owned(),
            byte: val_node.start_byte(),
        })?),
        "float" => AttrValue::Float(raw.parse().map_err(|_| WalkError::UnknownNode {
            position: "attr_entry",
            kind: val_node.kind().to_owned(),
            byte: val_node.start_byte(),
        })?),
        "string" => AttrValue::String(
            raw.strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .unwrap_or(raw)
                .to_owned(),
        ),
        _ => AttrValue::Bare(raw.to_owned()),
    };
    Ok(AttrEntry { key, value })
}

fn walk_bus(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let attrs = if let Some(block) = child_field_optional(node, "attrs") {
        named_children(block)
            .into_iter()
            .filter(|c| c.kind() == "attr_entry")
            .map(|c| walk_attr(c, source))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    let body = if let Some(target_node) = child_field_optional(node, "target") {
        let target = match target_node.kind() {
            "device_target" => {
                let raw = text(child_field(target_node, "profile")?, source)?;
                BusTarget {
                    kind: PortKind::Device,
                    value: strip_quotes(raw).to_owned(),
                    plugin: None,
                    preset: None,
                }
            }
            "osc_target" => {
                let raw = text(child_field(target_node, "addr")?, source)?;
                BusTarget {
                    kind: PortKind::Osc,
                    value: strip_quotes(raw).to_owned(),
                    plugin: None,
                    preset: None,
                }
            }
            "cv_target" => BusTarget {
                kind: PortKind::Cv,
                value: text(child_field(target_node, "pin")?, source)?.to_owned(),
                plugin: None,
                preset: None,
            },
            "midi_target" => {
                let raw = text(child_field(target_node, "port")?, source)?;
                BusTarget {
                    kind: PortKind::Midi,
                    value: strip_quotes(raw).to_owned(),
                    plugin: None,
                    preset: None,
                }
            }
            "audio_target" => {
                let raw = text(child_field(target_node, "port")?, source)?;
                BusTarget {
                    kind: PortKind::Audio,
                    value: strip_quotes(raw).to_owned(),
                    plugin: None,
                    preset: None,
                }
            }
            "synth_target" => {
                // The grammar makes the preset string optional, so the
                // `preset` field may be absent. Empty value means "use
                // the built-in default patch".
                let value = match child_field_optional(target_node, "preset") {
                    Some(p) => registry_name(p, source)?,
                    None => String::new(),
                };
                BusTarget {
                    kind: PortKind::Synth,
                    value,
                    plugin: None,
                    preset: None,
                }
            }
            "vst3_target" => {
                let path =
                    strip_quotes(text(child_field(target_node, "path")?, source)?).to_owned();
                let plugin = match child_field_optional(target_node, "plugin") {
                    Some(p) => Some(strip_quotes(text(p, source)?).to_owned()),
                    None => None,
                };
                let preset = match child_field_optional(target_node, "preset") {
                    Some(p) => Some(strip_quotes(text(p, source)?).to_owned()),
                    None => None,
                };
                BusTarget {
                    kind: PortKind::Vst3,
                    value: path,
                    plugin,
                    preset,
                }
            }
            "clap_target" => {
                let path =
                    strip_quotes(text(child_field(target_node, "path")?, source)?).to_owned();
                let plugin = match child_field_optional(target_node, "plugin") {
                    Some(p) => Some(strip_quotes(text(p, source)?).to_owned()),
                    None => None,
                };
                let preset = match child_field_optional(target_node, "preset") {
                    Some(p) => Some(strip_quotes(text(p, source)?).to_owned()),
                    None => None,
                };
                BusTarget {
                    kind: PortKind::Clap,
                    value: path,
                    plugin,
                    preset,
                }
            }
            other => {
                return Err(WalkError::UnknownNode {
                    position: "bus_target",
                    kind: other.to_owned(),
                    byte: target_node.start_byte(),
                });
            }
        };
        BusBody::Target(target)
    } else {
        let proj_node = child_field(node, "projection")?;
        BusBody::Projection(walk_expr(proj_node, source)?)
    };
    Ok(Stmt::BusDecl {
        span: source_span(node),
        name,
        body,
        attrs,
    })
}

fn registry_name(node: Node<'_>, source: &[u8]) -> Result<String, WalkError> {
    let raw = text(node, source)?;
    Ok(strip_quotes(raw).trim_start_matches(':').to_owned())
}

fn walk_instrument_target(node: Node<'_>, source: &[u8]) -> Result<(BusTarget, bool), WalkError> {
    let target = if node.kind() == "instrument_target" {
        named_children(node)
            .into_iter()
            .next()
            .ok_or_else(|| WalkError::MissingField {
                kind: node.kind().to_owned(),
                field: "target",
            })?
    } else {
        node
    };
    let percussion = target.kind() == "kit_target";
    if !matches!(target.kind(), "synth_target" | "kit_target") {
        return Err(WalkError::UnknownNode {
            position: "instrument target",
            kind: target.kind().to_owned(),
            byte: target.start_byte(),
        });
    }
    let value = child_field_optional(target, "preset")
        .map(|preset| registry_name(preset, source))
        .transpose()?
        .unwrap_or_else(|| "default".to_owned());
    Ok((
        BusTarget {
            kind: PortKind::Synth,
            value,
            plugin: None,
            preset: None,
        },
        percussion,
    ))
}

fn walk_instrument(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let span = source_span(node);
    let target = child_field(node, "target")?;
    if let Some(kit) = named_children(target)
        .into_iter()
        .find(|child| child.kind() == "configured_kit_target")
    {
        let strokes = children_field(kit, "stroke")
            .into_iter()
            .map(|stroke| {
                Ok(crate::ast::KitStroke {
                    name: text(child_field(stroke, "name")?, source)?.to_owned(),
                    preset: registry_name(child_field(stroke, "preset")?, source)?,
                })
            })
            .collect::<Result<_, WalkError>>()?;
        return Ok(Stmt::BusDecl {
            span,
            name,
            body: BusBody::Kit { strokes },
            attrs: Vec::new(),
        });
    }
    let (target, target_is_percussion) = walk_instrument_target(target, source)?;
    let declared_kind = text(child_field(node, "kind")?, source)?;
    let percussion = declared_kind == "percussion" || target_is_percussion;
    Ok(Stmt::InstrumentDecl {
        span,
        name,
        target,
        percussion,
    })
}

fn walk_voice(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let span = source_span(node);
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let body = walk_expr(child_field(node, "body")?, source)?;
    if let Some(target) = child_field_optional(node, "inline_target") {
        let (target, percussion) = walk_instrument_target(target, source)?;
        Ok(Stmt::InlineVoiceDecl {
            span,
            name,
            target,
            percussion,
            body,
        })
    } else {
        Ok(Stmt::VoiceDecl {
            span,
            name,
            bus: text(child_field(node, "bus")?, source)?.to_owned(),
            body,
        })
    }
}

fn walk_role_voices(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let source_expr = walk_expr(child_field(node, "source")?, source)?;
    let scheme = registry_name(child_field(node, "scheme")?, source)?;
    let bindings = children_field(node, "bindings")
        .into_iter()
        .map(|binding| {
            let role = registry_name(child_field(binding, "role")?, source)?;
            let voice = child_field_optional(binding, "voice")
                .map(|voice| text(voice, source).map(str::to_owned))
                .transpose()?
                .unwrap_or_else(|| role.clone());
            let bus = text(child_field(binding, "bus")?, source)?.to_owned();
            Ok(RoleVoiceBinding { role, voice, bus })
        })
        .collect::<Result<Vec<_>, WalkError>>()?;
    Ok(Stmt::RoleVoicesDecl {
        span: source_span(node),
        source: source_expr,
        scheme,
        bindings,
    })
}

fn walk_loop(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name_raw = text(child_field(node, "name")?, source)?;
    let name = strip_quotes(name_raw).to_owned();
    let voices = if child_field_optional(node, "voices_all").is_some() {
        SectionVoices::All
    } else if let Some(vn) = child_field_optional(node, "voices") {
        let names = named_children(vn)
            .into_iter()
            .filter(|c| c.kind() == "identifier")
            .map(|c| text(c, source).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        SectionVoices::Named { names }
    } else {
        SectionVoices::Unspecified
    };
    Ok(Stmt::LoopDecl {
        span: source_span(node),
        name,
        voices,
    })
}

fn walk_section(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let range_opt = child_field_optional(node, "range");
    let (unit, range) = if let Some(range_node) = range_opt {
        let br = BarRange {
            start: text(child_field(range_node, "start")?, source)?
                .parse()
                .map_err(|_| WalkError::UnknownNode {
                    position: "bar_range.start",
                    kind: range_node.kind().to_owned(),
                    byte: range_node.start_byte(),
                })?,
            end: text(child_field(range_node, "end")?, source)?
                .parse()
                .map_err(|_| WalkError::UnknownNode {
                    position: "bar_range.end",
                    kind: range_node.kind().to_owned(),
                    byte: range_node.start_byte(),
                })?,
        };
        let mut walker = node.walk();
        let unit_keyword = node
            .children(&mut walker)
            .find_map(|c| match c.utf8_text(source).ok() {
                Some("bars") => Some(SectionUnit::Bars),
                Some("cycles") => Some(SectionUnit::Cycles),
                Some("gongans") => Some(SectionUnit::Gongans),
                _ => None,
            })
            .ok_or_else(|| WalkError::UnknownNode {
                position: "section_decl.unit",
                kind: node.kind().to_owned(),
                byte: node.start_byte(),
            })?;
        (unit_keyword, Some(br))
    } else {
        (SectionUnit::Free, None)
    };
    let voices = if child_field_optional(node, "voices_all").is_some() {
        SectionVoices::All
    } else if let Some(vn) = child_field_optional(node, "voices") {
        let names = named_children(vn)
            .into_iter()
            .filter(|c| c.kind() == "identifier")
            .map(|c| text(c, source).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        SectionVoices::Named { names }
    } else {
        SectionVoices::Unspecified
    };
    let strategy = child_field_optional(node, "strategy")
        .map(|n| text(n, source).map(str::to_owned))
        .transpose()?
        .unwrap_or_default();
    let scene = child_field_optional(node, "scene")
        .map(|n| text(n, source).map(str::to_owned))
        .transpose()?
        .unwrap_or_default();
    let intensity = child_field_optional(node, "intensity")
        .map(|n| walk_expr(n, source))
        .transpose()?;
    let click =
        child_field_optional(node, "click").map(|n| text(n, source).is_ok_and(|t| t == "on"));
    let theory_override = if let Some(axis_node) = child_field_optional(node, "theory_overrides") {
        let value_node = child_field(node, "theory_value")?;
        Some(SectionTheoryOverride {
            axis: text(axis_node, source)?.to_owned(),
            value: walk_expr(value_node, source)?,
        })
    } else {
        None
    };
    let name_raw = text(child_field(node, "name")?, source)?;
    let name = name_raw
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .unwrap_or(name_raw)
        .to_owned();
    Ok(Stmt::SectionDecl {
        span: source_span(node),
        name,
        unit,
        range,
        voices,
        strategy,
        scene,
        intensity,
        theory_override,
        click,
    })
}

fn walk_click_decl(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let state_node = child_field(node, "state")?;
    let enabled = text(state_node, source)? == "on";
    // Defaults match the click-synth's documented baseline.
    let mut accent_on: u32 = 1;
    let mut volume_db: f32 = -12.0;
    let mut frequency_hz: f32 = 1000.0;
    let mut accent_frequency_hz: f32 = 1500.0;
    for kw_node in children_field(node, "kwargs") {
        if kw_node.kind() != "kwarg" {
            continue;
        }
        let kw = walk_kwarg(kw_node, source)?;
        let n = match &kw.value {
            Expr::Number { value, .. } => *value,
            Expr::Unary { op, operand } if op == "-" => match operand.as_ref() {
                Expr::Number { value, .. } => -*value,
                _ => continue,
            },
            _ => continue,
        };
        match kw.key.as_str() {
            "on" | "accent_on" => accent_on = (n.max(1.0) as u32).max(1),
            "volume" | "volume_db" => volume_db = n as f32,
            "frequency" | "freq" => frequency_hz = (n.max(1.0)) as f32,
            "accent_frequency" | "accent_freq" => {
                accent_frequency_hz = (n.max(1.0)) as f32;
            }
            _ => {}
        }
    }
    Ok(Stmt::ClickDecl {
        span: source_span(node),
        enabled,
        accent_on,
        volume_db,
        frequency_hz,
        accent_frequency_hz,
    })
}

fn walk_count_in_decl(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let bars_raw = text(child_field(node, "bars")?, source)?;
    let bars: u32 = bars_raw.parse().map_err(|_| WalkError::UnknownNode {
        position: "count_in_decl.bars",
        kind: node.kind().to_owned(),
        byte: node.start_byte(),
    })?;
    Ok(Stmt::CountInDecl {
        span: source_span(node),
        bars,
    })
}

fn walk_improv(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let kind = text(child_field(node, "kind")?, source)?.to_owned();
    let voices = children_field(node, "voices")
        .into_iter()
        .filter(|c| c.kind() == "identifier")
        .map(|c| text(c, source).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let options = if let Some(on) = child_field_optional(node, "options") {
        named_children(on)
            .into_iter()
            .filter(|c| c.kind() == "kwarg")
            .map(|c| walk_kwarg(c, source))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    let seed = child_field_optional(node, "seed")
        .map(|n| walk_expr(n, source))
        .transpose()?;
    let state = children_field(node, "state")
        .into_iter()
        .filter(|c| c.kind() == "improv_state")
        .map(|c| walk_improv_state(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    let handler = if let Some(hn) = child_field_optional(node, "handler") {
        named_children(hn)
            .into_iter()
            .filter(|c| c.kind() == "handler_clause")
            .map(|c| walk_handler_clause(c, source))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    Ok(Stmt::ImprovDecl {
        span: source_span(node),
        kind,
        voices,
        options,
        seed,
        state,
        handler,
    })
}

fn walk_improv_state(node: Node<'_>, source: &[u8]) -> Result<ImprovState, WalkError> {
    Ok(ImprovState {
        name: text(child_field(node, "name")?, source)?.to_owned(),
        value: walk_expr(child_field(node, "value")?, source)?,
    })
}

fn walk_handler_clause(node: Node<'_>, source: &[u8]) -> Result<HandlerClause, WalkError> {
    let op = text(child_field(node, "op")?, source)?.to_owned();
    let params = children_field(node, "params")
        .into_iter()
        .filter(|c| c.kind() == "identifier")
        .map(|c| text(c, source).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let body = walk_expr(child_field(node, "body")?, source)?;
    Ok(HandlerClause { op, params, body })
}

fn walk_transform(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let body = if let Some(body_node) = child_field_optional(node, "body") {
        TransformBody::Short {
            expr: walk_expr(body_node, source)?,
        }
    } else {
        let source_name = text(child_field(node, "source")?, source)?.to_owned();
        let target_name = text(child_field(node, "target")?, source)?.to_owned();
        let rules = children_field(node, "rules")
            .into_iter()
            .filter(|c| c.kind() == "transform_rule")
            .map(|c| {
                Ok(TransformRule {
                    lhs: walk_expr(child_field(c, "lhs")?, source)?,
                    rhs: walk_expr(child_field(c, "rhs")?, source)?,
                })
            })
            .collect::<Result<Vec<_>, WalkError>>()?;
        let complement = children_field(node, "complement")
            .into_iter()
            .filter(|c| c.kind() == "identifier")
            .map(|c| text(c, source).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        TransformBody::Long {
            source: source_name,
            target: target_name,
            rules,
            complement,
        }
    };
    Ok(Stmt::TransformDecl {
        span: source_span(node),
        name,
        body,
    })
}

fn walk_let(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    Ok(Stmt::LetDecl {
        span: source_span(node),
        name: text(child_field(node, "name")?, source)?.to_owned(),
        value: walk_expr(child_field(node, "value")?, source)?,
    })
}

fn walk_use(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let package = qualified_path(child_field(node, "package")?, source)?;
    let alias = child_field_optional(node, "alias")
        .map(|alias| text(alias, source).map(str::to_owned))
        .transpose()?
        .unwrap_or_default();
    let exposing = children_field(node, "exposing")
        .into_iter()
        .filter(|child| child.kind() == "identifier")
        .map(|child| text(child, source).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::UseDecl(PackageUse {
        span: source_span(node),
        package,
        alias,
        exposing,
    }))
}

fn walk_type_expr(node: Node<'_>, source: &[u8]) -> Result<TypeExpr, WalkError> {
    match node.kind() {
        "identifier" | "qualified_ident" => Ok(TypeExpr {
            span: source_span(node),
            path: qualified_path(node, source)?,
            arguments: Vec::new(),
            row: None,
            variant: None,
            effects: None,
        }),
        "type_application" => Ok(TypeExpr {
            span: source_span(node),
            path: qualified_path(child_field(node, "constructor")?, source)?,
            arguments: children_field(node, "arguments")
                .into_iter()
                .filter(Node::is_named)
                .map(|argument| walk_type_expr(argument, source))
                .collect::<Result<Vec<_>, _>>()?,
            row: None,
            variant: None,
            effects: None,
        }),
        "effectful_type" => {
            let mut ty = walk_type_expr(child_field(node, "type")?, source)?;
            ty.span = source_span(node);
            ty.effects = Some(Box::new(walk_effect_row(
                child_field(node, "effects")?,
                source,
            )?));
            Ok(ty)
        }
        "row_type" | "variant_type" => {
            let variant = node.kind() == "variant_type";
            let row = crate::ast::RowType {
                fields: children_field(node, "fields")
                    .into_iter()
                    .filter(Node::is_named)
                    .map(|field| {
                        if variant && child_field_optional(field, "type").is_none() {
                            Ok(crate::ast::TypedMember {
                                name: text(child_field(field, "name")?, source)?.to_owned(),
                                annotation: TypeExpr {
                                    span: source_span(field),
                                    path: vec!["Unit".to_owned()],
                                    arguments: Vec::new(),
                                    row: None,
                                    variant: None,
                                    effects: None,
                                },
                            })
                        } else {
                            walk_typed_member(field, "type", source)
                        }
                    })
                    .collect::<Result<_, _>>()?,
                tail: child_field_optional(node, "tail")
                    .map(|tail| text(tail, source).map(str::to_owned))
                    .transpose()?,
            };
            let (row, variant) = if variant {
                (None, Some(Box::new(row)))
            } else {
                (Some(row), None)
            };
            Ok(TypeExpr {
                span: source_span(node),
                path: Vec::new(),
                arguments: Vec::new(),
                row,
                variant,
                effects: None,
            })
        }
        other => Err(WalkError::UnknownNode {
            position: "type expression",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_typed_member(
    node: Node<'_>,
    kind: &'static str,
    source: &[u8],
) -> Result<crate::ast::TypedMember, WalkError> {
    Ok(crate::ast::TypedMember {
        name: text(child_field(node, "name")?, source)?.to_owned(),
        annotation: walk_type_expr(child_field(node, kind)?, source)?,
    })
}

fn walk_type_signature(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let (effects, effect_tail) = child_field_optional(node, "effects")
        .map(|row| walk_effect_row(row, source))
        .transpose()?
        .map_or((None, None), |row| (Some(row.instances), row.tail));
    Ok(Stmt::TypeSignatureDecl {
        span: source_span(node),
        name: text(child_field(node, "name")?, source)?.to_owned(),
        annotation: walk_type_expr(child_field(node, "annotation")?, source)?,
        effects,
        effect_tail,
    })
}

fn walk_effect_row(
    node: Node<'_>,
    source: &[u8],
) -> Result<crate::ast::EffectRowAnnotation, WalkError> {
    let names = |field| {
        children_field(node, field)
            .into_iter()
            .filter(Node::is_named)
            .map(|name| text(name, source).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()
    };
    let tail = child_field_optional(node, "tail")
        .map(|tail| {
            Ok(crate::ast::EffectTailAnnotation {
                name: text(tail, source)?.to_owned(),
                lacks: names("lacks")?,
            })
        })
        .transpose()?;
    Ok(crate::ast::EffectRowAnnotation {
        instances: names("instances")?,
        tail,
    })
}
fn walk_effect(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    Ok(Stmt::EffectDecl {
        span: source_span(node),
        instance: text(child_field(node, "instance")?, source)?.to_owned(),
        operation: text(child_field(node, "operation")?, source)?.to_owned(),
        parameters: children_field(node, "parameters")
            .into_iter()
            .filter(Node::is_named)
            .map(|param| walk_type_expr(param, source))
            .collect::<Result<_, _>>()?,
        result: walk_type_expr(child_field(node, "result")?, source)?,
        elaborator: child_field_optional(node, "elaborator")
            .map(|name| text(name, source).map(str::to_owned))
            .transpose()?,
    })
}

fn walk_effect_law(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name_field = |field| text(child_field(node, field)?, source).map(str::to_owned);
    let span = source_span(node);
    let instance = name_field("instance")?;
    let name = name_field("name")?;
    if node.kind() == "effect_law_decl" {
        Ok(Stmt::EffectLawDecl {
            span,
            instance,
            name,
            left: name_field("left")?,
            right: name_field("right")?,
        })
    } else {
        let list = child_field(node, "domains")?;
        let domains = list
            .named_children(&mut list.walk())
            .filter(|child| !child.is_extra())
            .map(|child| walk_expr(child, source))
            .collect::<Result<_, _>>()?;
        Ok(Stmt::HandlerLawCheck {
            span,
            instance,
            name,
            handler: name_field("handler")?,
            domains,
        })
    }
}

fn walk_value_param(node: Node<'_>, source: &[u8]) -> Result<ValueParam, WalkError> {
    Ok(ValueParam {
        name: text(child_field(node, "name")?, source)?.to_owned(),
        annotation: child_field_optional(node, "annotation")
            .map(|annotation| walk_type_expr(annotation, source))
            .transpose()?,
    })
}

fn walk_value(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    Ok(Stmt::ValueDecl {
        span: source_span(node),
        name: text(child_field(node, "name")?, source)?.to_owned(),
        params: children_field(node, "params")
            .into_iter()
            .filter(|child| child.kind() == "value_param")
            .map(|param| walk_value_param(param, source))
            .collect::<Result<Vec<_>, _>>()?,
        value: walk_expr(child_field(node, "value")?, source)?,
    })
}

fn walk_import(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let src_node = child_field(node, "source")?;
    let raw = text(src_node, source)?;
    let src_text = if src_node.kind() == "string" {
        raw.strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or(raw)
            .to_owned()
    } else {
        raw.to_owned()
    };
    let alias = child_field_optional(node, "alias")
        .map(|n| text(n, source).map(str::to_owned))
        .transpose()?
        .unwrap_or_default();
    Ok(Stmt::ImportDecl {
        span: source_span(node),
        source: src_text,
        alias,
    })
}

fn walk_export(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let names = children_field(node, "what")
        .into_iter()
        .filter(|c| c.kind() == "identifier")
        .map(|c| text(c, source).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::ExportDecl {
        span: source_span(node),
        names,
    })
}

/// Walk a zoom-selector. The grammar's `_zoom_selector` is hidden,
/// so its head literal (`section` / `voice` / `phrase` / `tick` /
/// `cycle`) and named fields appear directly under `parent`. We
/// scan `parent`'s children to find the head literal token, then
/// pull the matching fields.
fn walk_zoom_selector(parent: Node<'_>, source: &[u8]) -> Result<ZoomSelector, WalkError> {
    let mut head: Option<&str> = None;
    let mut walker = parent.walk();
    for child in parent.children(&mut walker) {
        match child.kind() {
            "section" | "voice" | "phrase" | "tick" | "cycle" => {
                head = Some(child.kind());
                break;
            }
            _ => {}
        }
    }
    match head {
        Some("section") => Ok(ZoomSelector::Section {
            name: strip_quotes(text(child_field(parent, "name")?, source)?).to_owned(),
        }),
        Some("voice") => {
            let name_raw = text(child_field(parent, "name")?, source)?;
            let name = strip_quotes(name_raw).to_owned();
            let inner = child_field_optional(parent, "inner")
                .map(|n| walk_zoom_selector(n, source))
                .transpose()?
                .map(Box::new);
            Ok(ZoomSelector::Voice { name, inner })
        }
        Some("phrase") => Ok(ZoomSelector::Phrase {
            name: strip_quotes(text(child_field(parent, "name")?, source)?).to_owned(),
        }),
        Some("tick") => Ok(ZoomSelector::Tick {
            range: walk_bar_range(child_field(parent, "range")?, source)?,
        }),
        Some("cycle") => Ok(ZoomSelector::Cycle {
            range: walk_bar_range(child_field(parent, "range")?, source)?,
        }),
        _ => Err(WalkError::MissingField {
            kind: parent.kind().to_owned(),
            field: "<zoom selector head>",
        }),
    }
}

fn walk_bar_range(node: Node<'_>, source: &[u8]) -> Result<BarRange, WalkError> {
    Ok(BarRange {
        start: text(child_field(node, "start")?, source)?
            .parse()
            .map_err(|_| WalkError::UnknownNode {
                position: "bar_range.start",
                kind: node.kind().to_owned(),
                byte: node.start_byte(),
            })?,
        end: text(child_field(node, "end")?, source)?
            .parse()
            .map_err(|_| WalkError::UnknownNode {
                position: "bar_range.end",
                kind: node.kind().to_owned(),
                byte: node.start_byte(),
            })?,
    })
}

fn strip_quotes(s: &str) -> &str {
    s.strip_prefix('\'')
        .and_then(|r| r.strip_suffix('\''))
        .unwrap_or(s)
}

fn walk_album(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    Ok(Stmt::AlbumDecl {
        span: source_span(node),
        name: text(child_field(node, "name")?, source)?.to_owned(),
        value: walk_expr(child_field(node, "value")?, source)?,
    })
}

fn walk_cue(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let raw = text(child_field(node, "name")?, source)?;
    Ok(Stmt::CueDecl {
        span: source_span(node),
        name: strip_quotes(raw).to_owned(),
        trigger: walk_expr(child_field(node, "trigger")?, source)?,
    })
}

fn walk_on_cue(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let raw = text(child_field(node, "name")?, source)?;
    Ok(Stmt::OnCueDecl {
        span: source_span(node),
        name: strip_quotes(raw).to_owned(),
        body: walk_expr(child_field(node, "body")?, source)?,
    })
}

fn walk_constraint(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let params = children_field(node, "params")
        .into_iter()
        .filter(|c| c.kind() == "identifier")
        .map(|c| text(c, source).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let body = walk_expr(child_field(node, "body")?, source)?;
    Ok(Stmt::ConstraintDecl {
        span: source_span(node),
        name,
        params,
        body,
    })
}

fn walk_markov_symbol(node: Node<'_>, source: &[u8]) -> Result<Expr, WalkError> {
    let inner = if node.kind() == "markov_symbol" {
        named_children(node)
            .into_iter()
            .next()
            .ok_or_else(|| WalkError::MissingField {
                kind: node.kind().to_owned(),
                field: "<symbol>",
            })?
    } else {
        node
    };
    match inner.kind() {
        "dist_integer" | "integer" => {
            let raw = text(inner, source)?;
            let value = raw.parse::<i64>().map_err(|_| WalkError::UnknownNode {
                position: "markov symbol",
                kind: inner.kind().to_owned(),
                byte: inner.start_byte(),
            })?;
            Ok(Expr::Number {
                value: value as f64,
                is_float: false,
                unit: String::new(),
            })
        }
        "string" | "mini_string" => {
            let raw = text(inner, source)?;
            Ok(Expr::StringLit {
                value: raw
                    .strip_prefix('\'')
                    .and_then(|value| value.strip_suffix('\''))
                    .or_else(|| {
                        raw.strip_prefix('"')
                            .and_then(|value| value.strip_suffix('"'))
                    })
                    .unwrap_or(raw)
                    .to_owned(),
            })
        }
        other => Err(WalkError::UnknownNode {
            position: "markov symbol",
            kind: other.to_owned(),
            byte: inner.start_byte(),
        }),
    }
}

fn walk_markov(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let order_node = child_field(node, "order")?;
    let order = text(order_node, source)?
        .parse::<u64>()
        .map_err(|_| WalkError::UnknownNode {
            position: "markov order",
            kind: order_node.kind().to_owned(),
            byte: order_node.start_byte(),
        })?;
    let mut args = vec![Expr::Number {
        value: order as f64,
        is_float: false,
        unit: String::new(),
    }];
    let func = if let Some(voice) = child_field_optional(node, "voice") {
        let axis = text(child_field(node, "axis")?, source)?
            .trim_start_matches(':')
            .to_owned();
        args.push(Expr::Symbol { name: axis });
        args.push(Expr::Identifier {
            span: source_span(voice),
            name: text(voice, source)?.to_owned(),
        });
        "markov_estimate"
    } else {
        let table = child_field(node, "table")?;
        let states = named_children(table)
            .into_iter()
            .filter(|child| child.kind() == "markov_state_entry")
            .map(|entry| {
                let state = walk_markov_symbol(child_field(entry, "state")?, source)?;
                let transitions = named_children(entry)
                    .into_iter()
                    .filter(|child| child.kind() == "markov_transition")
                    .map(|transition| {
                        let next = walk_markov_symbol(child_field(transition, "next")?, source)?;
                        let weight_node = child_field(transition, "weight")?;
                        let weight = text(weight_node, source)?.parse::<u64>().map_err(|_| {
                            WalkError::UnknownNode {
                                position: "markov weight",
                                kind: weight_node.kind().to_owned(),
                                byte: weight_node.start_byte(),
                            }
                        })?;
                        Ok(Expr::TupleExpr {
                            items: vec![
                                next,
                                Expr::Number {
                                    value: weight as f64,
                                    is_float: false,
                                    unit: String::new(),
                                },
                            ],
                        })
                    })
                    .collect::<Result<Vec<_>, WalkError>>()?;
                Ok(Expr::TupleExpr {
                    items: vec![state, Expr::ListExpr { items: transitions }],
                })
            })
            .collect::<Result<Vec<_>, WalkError>>()?;
        args.push(Expr::ListExpr { items: states });
        "markov_inline"
    };
    Ok(Stmt::LetDecl {
        span: source_span(node),
        name,
        value: Expr::Call {
            span: source_span(node),
            func: func.to_owned(),
            args,
            kwargs: Vec::new(),
        },
    })
}

fn walk_zoom(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let selector = walk_zoom_selector(node, source)?;
    let body = children_field(node, "body")
        .into_iter()
        .map(|c| walk_stmt(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::ZoomBlock {
        span: source_span(node),
        selector,
        body,
    })
}

fn walk_hook(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let event = text(child_field(node, "event")?, source)?.to_owned();
    let body = children_field(node, "body")
        .into_iter()
        .map(|c| walk_stmt(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::HookDecl {
        span: source_span(node),
        event,
        body,
    })
}

fn walk_module(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let params = children_field(node, "params")
        .into_iter()
        .filter(|c| c.kind() == "module_param")
        .map(|c| walk_module_param(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    let extends = children_field(node, "extends")
        .into_iter()
        .map(|c| text(c, source).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let exports = children_field(node, "exports")
        .into_iter()
        .filter(|c| c.kind() == "identifier")
        .map(|c| text(c, source).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let body = children_field(node, "body")
        .into_iter()
        .map(|c| walk_stmt(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::ModuleDecl {
        span: source_span(node),
        name,
        params,
        signature: child_field_optional(node, "signature")
            .map(|node| text(node, source).map(str::to_owned))
            .transpose()?,
        extends,
        exports,
        body,
    })
}

fn walk_module_param(node: Node<'_>, source: &[u8]) -> Result<ModuleParam, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let sort = child_field_optional(node, "sort")
        .map(|n| text(n, source).map(str::to_owned))
        .transpose()?
        .unwrap_or_default();
    let default = child_field_optional(node, "default")
        .map(|n| walk_expr(n, source))
        .transpose()?;
    Ok(ModuleParam {
        name,
        sort,
        default,
    })
}

fn walk_macro(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let range = child_field_optional(node, "range")
        .map(|n| {
            let nums: Vec<f64> = named_children(n)
                .into_iter()
                .map(|c| {
                    text(c, source)?
                        .parse()
                        .map_err(|_| WalkError::UnknownNode {
                            position: "macro_range",
                            kind: c.kind().to_owned(),
                            byte: c.start_byte(),
                        })
                })
                .collect::<Result<_, _>>()?;
            if nums.len() < 2 {
                return Err(WalkError::MissingField {
                    kind: "macro_range".into(),
                    field: "<lo,hi>",
                });
            }
            Ok(MacroRange {
                lo: nums[0],
                hi: nums[1],
            })
        })
        .transpose()?;
    let params = children_field(node, "params")
        .into_iter()
        .filter(|c| c.kind() == "macro_param")
        .map(|c| walk_macro_param(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    let body = if let Some(body_node) = child_field_optional(node, "body") {
        MacroBody::Expr {
            body: walk_expr(body_node, source)?,
        }
    } else {
        let rows = children_field(node, "controls")
            .into_iter()
            .filter(|c| c.kind() == "macro_control")
            .map(|c| walk_macro_control(c, source))
            .collect::<Result<Vec<_>, _>>()?;
        MacroBody::Controls { rows }
    };
    Ok(Stmt::MacroDecl {
        span: source_span(node),
        name,
        range,
        params,
        body,
    })
}

fn walk_macro_param(node: Node<'_>, source: &[u8]) -> Result<MacroParam, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let sort = child_field_optional(node, "sort")
        .map(|n| text(n, source).map(str::to_owned))
        .transpose()?;
    let default = child_field_optional(node, "default")
        .map(|n| walk_expr(n, source))
        .transpose()?;
    Ok(MacroParam {
        name,
        sort,
        default,
    })
}

fn walk_macro_control(node: Node<'_>, source: &[u8]) -> Result<MacroControl, WalkError> {
    let target = qualified_path(child_field(node, "target")?, source)?;
    let range_low = walk_expr(child_field(node, "range_low")?, source)?;
    let range_high = walk_expr(child_field(node, "range_high")?, source)?;
    let unit = child_field_optional(node, "unit")
        .map(|n| text(n, source).map(str::to_owned))
        .transpose()?;
    Ok(MacroControl {
        target,
        range_low,
        range_high,
        unit,
    })
}

fn walk_mod(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let source_node = child_field(node, "source")?;
    let source_v = match source_node.kind() {
        "lfo_source" => {
            let kwargs = named_children(source_node)
                .into_iter()
                .filter(|c| c.kind() == "kwarg")
                .map(|c| walk_kwarg(c, source))
                .collect::<Result<Vec<_>, _>>()?;
            ModSource::Lfo { kwargs }
        }
        "env_source" => {
            let mut kwargs = Vec::new();
            let mut trigger: Option<Expr> = None;
            for child in named_children(source_node) {
                if child.kind() == "kwarg" {
                    kwargs.push(walk_kwarg(child, source)?);
                } else {
                    trigger = Some(walk_expr(child, source)?);
                }
            }
            ModSource::Env { kwargs, trigger }
        }
        "follow_source" => {
            let src = walk_expr(child_field(source_node, "source")?, source)?;
            let kwargs = named_children(source_node)
                .into_iter()
                .filter(|c| c.kind() == "kwarg")
                .map(|c| walk_kwarg(c, source))
                .collect::<Result<Vec<_>, _>>()?;
            ModSource::Follow {
                source: src,
                kwargs,
            }
        }
        "cc_source" => {
            let n = text(child_field(source_node, "number")?, source)?
                .parse()
                .map_err(|_| WalkError::UnknownNode {
                    position: "cc_source",
                    kind: source_node.kind().to_owned(),
                    byte: source_node.start_byte(),
                })?;
            ModSource::Cc { number: n }
        }
        _ => ModSource::Expr {
            body: walk_expr(source_node, source)?,
        },
    };
    Ok(Stmt::ModDecl {
        span: source_span(node),
        name,
        source: source_v,
    })
}

fn walk_send(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let kind = text(child_field(node, "kind")?, source)?.to_owned();
    let kwargs = named_children(node)
        .into_iter()
        .filter(|c| c.kind() == "kwarg")
        .map(|c| walk_kwarg(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::SendDecl {
        span: source_span(node),
        name,
        chain: EffectChain { kind, kwargs },
    })
}

fn walk_fx(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let track = text(child_field(node, "track")?, source)?.to_owned();
    let kind = text(child_field(node, "kind")?, source)?.to_owned();
    let kwargs = named_children(node)
        .into_iter()
        .filter(|c| c.kind() == "kwarg")
        .map(|c| walk_kwarg(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::FxDecl {
        span: source_span(node),
        track,
        chain: EffectChain { kind, kwargs },
    })
}

fn walk_param_mapping(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let target_node = child_field(node, "target")?;
    let host = text(child_field(target_node, "host")?, source)?.to_owned();
    let param_node = child_field(target_node, "param")?;
    let param = match param_node.kind() {
        "string" => strip_quotes(text(param_node, source)?).to_owned(),
        _ => text(param_node, source)?.to_owned(),
    };
    let expr = walk_expr(child_field(node, "expr")?, source)?;
    Ok(Stmt::ParamMapping {
        span: source_span(node),
        host,
        param,
        expr,
    })
}

fn walk_scene(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let raw = text(child_field(node, "name")?, source)?;
    let name = strip_quotes(raw).to_owned();
    let body = named_children(node)
        .into_iter()
        .filter(|c| matches!(c.kind(), "scene_mute" | "scene_unmute" | "scene_set"))
        .map(|c| walk_scene_action(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::SceneDecl {
        span: source_span(node),
        name,
        body,
    })
}

fn walk_scene_action(node: Node<'_>, source: &[u8]) -> Result<SceneAction, WalkError> {
    match node.kind() {
        "scene_mute" => {
            let voices = ident_list_voices(child_field(node, "voices")?, source)?;
            Ok(SceneAction::Mute { voices })
        }
        "scene_unmute" => {
            let voices = match child_field_optional(node, "voices") {
                Some(n) => Some(ident_list_voices(n, source)?),
                None => None,
            };
            Ok(SceneAction::Unmute { voices })
        }
        "scene_set" => {
            let target = qualified_path(child_field(node, "target")?, source)?;
            let value = walk_expr(child_field(node, "value")?, source)?;
            Ok(SceneAction::Set { target, value })
        }
        other => Err(WalkError::UnknownNode {
            position: "scene action",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn ident_list_voices(node: Node<'_>, source: &[u8]) -> Result<Vec<String>, WalkError> {
    named_children(node)
        .into_iter()
        .filter(|c| c.kind() == "identifier")
        .map(|c| text(c, source).map(str::to_owned))
        .collect::<Result<_, _>>()
}

fn walk_device(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let profile = qualified_path(child_field(node, "profile")?, source)?;
    let attrs = named_children(node)
        .into_iter()
        .filter(|c| c.kind() == "attr_entry")
        .map(|c| walk_attr(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::DeviceDecl {
        span: source_span(node),
        name,
        profile,
        attrs,
    })
}

fn walk_surface(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let mut body = Vec::new();
    let total = u32::try_from(node.child_count()).unwrap_or(u32::MAX);
    for i in 0..total {
        let Some(child) = node.child(i) else { continue };
        let Some(field_name) = node.field_name_for_child(i) else {
            continue;
        };
        match field_name {
            "layout" => body.push(SurfaceClause::Layout {
                body: walk_expr(child, source)?,
            }),
            "protocol" => {
                let raw = text(child, source)?;
                body.push(SurfaceClause::ControlProtocol {
                    protocol: strip_quotes(raw).to_owned(),
                });
            }
            "caps" => body.push(SurfaceClause::Caps {
                body: walk_expr(child, source)?,
            }),
            _ => {}
        }
    }
    Ok(Stmt::SurfaceDecl {
        span: source_span(node),
        name,
        body,
    })
}

fn walk_mapping(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let surface = text(child_field(node, "surface")?, source)?.to_owned();
    let kind_text = text(child_field(node, "kind")?, source)?;
    let is_bind = kind_text == ":=";
    let rules = named_children(node)
        .into_iter()
        .filter(|c| matches!(c.kind(), "binding_rule" | "event_rule"))
        .map(|c| walk_mapping_rule(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Stmt::MappingDecl {
        span: source_span(node),
        surface,
        is_bind,
        rules,
    })
}

fn walk_mapping_rule(node: Node<'_>, source: &[u8]) -> Result<MappingRule, WalkError> {
    match node.kind() {
        "binding_rule" => {
            let sensor = walk_sensor_pat(node, source)?;
            let target = walk_expr(child_field(node, "target")?, source)?;
            let modifiers = match child_field_optional(node, "modifiers") {
                Some(m) => named_children(m)
                    .into_iter()
                    .filter(|c| c.kind() == "binding_modifier")
                    .map(|c| walk_binding_modifier(c, source))
                    .collect::<Result<Vec<_>, _>>()?,
                None => Vec::new(),
            };
            Ok(MappingRule::Binding {
                sensor,
                target,
                modifiers,
            })
        }
        "event_rule" => {
            let event_text = text(child_field(node, "event")?, source)?;
            let event = match event_text {
                "press" => EventKind::Press,
                "release" => EventKind::Release,
                "hold" => EventKind::Hold,
                _ => {
                    return Err(WalkError::UnknownNode {
                        position: "event_rule.event",
                        kind: event_text.to_owned(),
                        byte: node.start_byte(),
                    });
                }
            };
            let sensor = walk_sensor_pat(node, source)?;
            let duration_ms = child_field_optional(node, "duration")
                .map(|n| walk_expr(n, source))
                .transpose()?;
            let action = walk_expr(child_field(node, "action")?, source)?;
            Ok(MappingRule::Event {
                event,
                sensor,
                duration_ms,
                action: Box::new(action),
            })
        }
        other => Err(WalkError::UnknownNode {
            position: "mapping rule",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_sensor_pat(parent: Node<'_>, source: &[u8]) -> Result<SensorPat, WalkError> {
    let kind_node = child_field(parent, "kind")?;
    let kind = text(kind_node, source)?.to_owned();
    let index_children: Vec<Node<'_>> = children_field(parent, "index")
        .into_iter()
        .filter(Node::is_named)
        .collect();
    let index = if index_children.is_empty() {
        None
    } else {
        Some(walk_sensor_index_from_children(
            parent,
            &index_children,
            source,
        )?)
    };
    Ok(SensorPat { kind, index })
}

fn walk_sensor_index_from_children(
    parent: Node<'_>,
    children: &[Node<'_>],
    source: &[u8],
) -> Result<SensorIndex, WalkError> {
    if children.len() == 1 {
        return walk_sensor_index(children[0], source);
    }
    let all_ints = children.iter().all(|c| c.kind() == "integer");
    if all_ints {
        let values: Vec<i64> = children
            .iter()
            .map(|c| {
                text(*c, source)?
                    .parse()
                    .map_err(|_| WalkError::UnknownNode {
                        position: "sensor_index integer list",
                        kind: c.kind().to_owned(),
                        byte: c.start_byte(),
                    })
            })
            .collect::<Result<_, _>>()?;
        let saw_bracket = {
            let mut walker = parent.walk();
            parent.children(&mut walker).any(|c| c.kind() == "[")
        };
        if children.len() == 2 && !saw_bracket {
            return Ok(SensorIndex::Pair {
                row: values[0],
                col: values[1],
            });
        }
        return Ok(SensorIndex::List { values });
    }
    let all_ranges = children.iter().all(|c| c.kind() == "bar_range");
    if all_ranges && children.len() == 2 {
        let rows = walk_bar_range(children[0], source)?;
        let cols = walk_bar_range(children[1], source)?;
        return Ok(SensorIndex::RangePair { rows, cols });
    }
    Err(WalkError::UnknownNode {
        position: "sensor_index (multi)",
        kind: children[0].kind().to_owned(),
        byte: children[0].start_byte(),
    })
}

fn walk_sensor_index(node: Node<'_>, source: &[u8]) -> Result<SensorIndex, WalkError> {
    match node.kind() {
        "integer" => Ok(SensorIndex::Integer {
            value: text(node, source)?
                .parse()
                .map_err(|_| WalkError::UnknownNode {
                    position: "sensor_index integer",
                    kind: node.kind().to_owned(),
                    byte: node.start_byte(),
                })?,
        }),
        "symbol" => Ok(SensorIndex::Symbol {
            name: text(node, source)?.trim_start_matches(':').to_owned(),
        }),
        "bar_range" => Ok(SensorIndex::Range {
            range: walk_bar_range(node, source)?,
        }),
        _ => {
            let kids = named_children(node);
            if !kids.is_empty() && kids.iter().all(|c| c.kind() == "integer") {
                let values: Vec<i64> = kids
                    .iter()
                    .map(|c| {
                        text(*c, source)?
                            .parse()
                            .map_err(|_| WalkError::UnknownNode {
                                position: "sensor_index list/pair",
                                kind: c.kind().to_owned(),
                                byte: c.start_byte(),
                            })
                    })
                    .collect::<Result<_, _>>()?;
                if kids.len() == 2 {
                    return Ok(SensorIndex::Pair {
                        row: values[0],
                        col: values[1],
                    });
                }
                return Ok(SensorIndex::List { values });
            }
            if kids.len() == 2 && kids.iter().all(|c| c.kind() == "bar_range") {
                let rows = walk_bar_range(kids[0], source)?;
                let cols = walk_bar_range(kids[1], source)?;
                return Ok(SensorIndex::RangePair { rows, cols });
            }
            Err(WalkError::UnknownNode {
                position: "sensor_index",
                kind: node.kind().to_owned(),
                byte: node.start_byte(),
            })
        }
    }
}

fn walk_binding_modifier(node: Node<'_>, source: &[u8]) -> Result<BindingModifier, WalkError> {
    let key = text(child_field(node, "key")?, source)?.to_owned();
    let value = child_field_optional(node, "value")
        .map(|n| walk_expr(n, source))
        .transpose()?;
    Ok(BindingModifier { key, value })
}

fn walk_stmt(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    match node.kind() {
        "directive" | "meter_directive" => walk_directive(node, source),
        "click_decl" => walk_click_decl(node, source),
        "count_in_decl" => walk_count_in_decl(node, source),
        "theory_decl" => walk_theory(node, source),
        "markov_decl" => walk_markov(node, source),
        "bus_decl" => walk_bus(node, source),
        "instrument_decl" => walk_instrument(node, source),
        "voice_decl" => walk_voice(node, source),
        "role_voices_decl" => walk_role_voices(node, source),
        "section_decl" => walk_section(node, source),
        "loop_decl" => walk_loop(node, source),
        "improv_decl" => walk_improv(node, source),
        "transform_decl" => walk_transform(node, source),
        "let_decl" => walk_let(node, source),
        "use_decl" => walk_use(node, source),
        "type_signature_decl" => walk_type_signature(node, source),
        "effect_decl" => walk_effect(node, source),
        "effect_law_decl" | "handler_law_check" => walk_effect_law(node, source),
        "lens_law_check" => Ok(Stmt::LensLawCheck {
            span: source_span(node),
            name: text(child_field(node, "name")?, source)?.to_owned(),
            wholes: walk_expr(child_field(node, "wholes")?, source)?,
            parts: walk_expr(child_field(node, "parts")?, source)?,
        }),
        "value_decl" => walk_value(node, source),
        "import_decl" => walk_import(node, source),
        "export_decl" => walk_export(node, source),
        "module_decl" => walk_module(node, source),
        "module_signature" => Ok(Stmt::ModuleSignatureDecl {
            span: source_span(node),
            name: text(child_field(node, "name")?, source)?.to_owned(),
            members: children_field(node, "members")
                .into_iter()
                .filter(|member| member.kind() == "type_signature_decl")
                .map(|member| walk_typed_member(member, "annotation", source))
                .collect::<Result<_, _>>()?,
        }),
        "module_application" => Ok(Stmt::ModuleApplyDecl {
            span: source_span(node),
            name: text(child_field(node, "name")?, source)?.to_owned(),
            functor: text(child_field(node, "functor")?, source)?.to_owned(),
            arguments: children_field(node, "arguments")
                .into_iter()
                .filter(Node::is_named)
                .map(|argument| text(argument, source).map(str::to_owned))
                .collect::<Result<_, _>>()?,
        }),
        "cue_decl" => walk_cue(node, source),
        "on_cue_decl" => walk_on_cue(node, source),
        "solver_decl" => walk_solver(node, source),
        "constraint_decl" => walk_constraint(node, source),
        "zoom_block" => walk_zoom(node, source),
        "hook_decl" => walk_hook(node, source),
        "album_decl" => walk_album(node, source),
        "macro_decl" => walk_macro(node, source),
        "performance_macro" | "performance_route" => walk_performance(node, source),
        "mod_decl" => walk_mod(node, source),
        "send_decl" => walk_send(node, source),
        "fx_decl" => walk_fx(node, source),
        "param_mapping_decl" => walk_param_mapping(node, source),
        "scene_decl" => walk_scene(node, source),
        "device_decl" => walk_device(node, source),
        "surface_decl" => walk_surface(node, source),
        "mapping_decl" => walk_mapping(node, source),
        "record_decl" => walk_record(node, source),
        "group_decl" => walk_group(node, source),
        "send_route" => walk_send_route(node, source),
        "tempo_event" => walk_tempo_event(node, source),
        "input_decl" => walk_input(node, source),
        "route_decl" => walk_route(node, source),
        "midi_clock_decl" => walk_midi_clock(node, source),
        other => Err(WalkError::UnknownNode {
            position: "top-level statement",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_solver(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let unknown = |position, child: Node<'_>| WalkError::UnknownNode {
        position,
        kind: text(child, source).unwrap_or(child.kind()).to_owned(),
        byte: child.start_byte(),
    };
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let var_node = child_field(node, "var_order")?;
    let var_order = match text(var_node, source)? {
        "lex" => VarOrder::Lex,
        "min_domain" => VarOrder::MinDomain,
        "dom_wdeg" => VarOrder::DomWdeg,
        "metric_weight_first" => VarOrder::MetricWeightFirst,
        "interlock_pairs_first" => VarOrder::InterlockPairsFirst,
        _ => return Err(unknown("solver variable order", var_node)),
    };
    let value_order_node = child_field(node, "val_order")?;
    let value_order_raw = text(value_order_node, source)?;
    let value_order = match value_order_raw {
        "lex" => ValOrder::Lex,
        "weighted_random" => ValOrder::WeightedRandom,
        raw if raw.starts_with("nearest(") => {
            let anchor = child_field(value_order_node, "anchor")?;
            let anchor_text = text(anchor, source)?;
            ValOrder::NearestTo(anchor_text.parse::<u16>().map_or_else(
                |_| AnchorRef::Voice(anchor_text.to_owned()),
                AnchorRef::Pitch,
            ))
        }
        _ => return Err(unknown("solver value order", value_order_node)),
    };
    let explore_node = child_field(node, "explore")?;
    let explore_raw = text(explore_node, source)?;
    let explore = if explore_raw == "dfs" {
        Explore::Dfs { backjump: false }
    } else if explore_raw.starts_with("dfs(") {
        Explore::Dfs {
            backjump: child_field_optional(explore_node, "backjump")
                .is_some_and(|value| text(value, source).is_ok_and(|value| value == "true")),
        }
    } else {
        return Err(unknown("solver exploration strategy", explore_node));
    };
    let seed = child_field_optional(node, "seed")
        .map(|seed| {
            text(seed, source)?
                .parse::<u64>()
                .map_err(|_| unknown("solver seed", seed))
        })
        .transpose()?;
    Ok(Stmt::SolverDecl {
        span: source_span(node),
        name,
        plan: SearchPlan {
            var_order,
            val_order: value_order,
            explore,
            seed,
        },
    })
}

fn walk_record(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let fields = children_field(node, "fields")
        .into_iter()
        .filter(|c| c.kind() == "record_field")
        .map(|c| {
            let fname = text(child_field(c, "name")?, source)?.to_owned();
            let sort = walk_sort_expr(child_field(c, "sort")?, source)?;
            Ok(RecordField { name: fname, sort })
        })
        .collect::<Result<Vec<_>, WalkError>>()?;
    Ok(Stmt::RecordDecl {
        span: source_span(node),
        name,
        fields,
    })
}

fn walk_signed_number(node: Node<'_>, source: &[u8]) -> Result<f64, WalkError> {
    let mag_node = child_field(node, "magnitude")?;
    let mag_text = text(mag_node, source)?;
    let value: f64 = mag_text.parse().map_err(|_| WalkError::InvalidPitch {
        token: mag_text.to_owned(),
    })?;
    let sign = child_field_optional(node, "sign").is_some();
    Ok(if sign { -value } else { value })
}

fn walk_group(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let submix = child_field_optional(node, "submix").is_some();
    let mute = child_field_optional(node, "mute").is_some();
    let solo = child_field_optional(node, "solo").is_some();
    let members = children_field(node, "members")
        .into_iter()
        .filter(|c| c.kind() == "identifier")
        .map(|c| text(c, source).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let volume_db = child_field_optional(node, "volume")
        .map(|n| walk_signed_number(n, source))
        .transpose()?
        .map(|v| v as f32);
    let pan = child_field_optional(node, "pan")
        .map(|n| walk_signed_number(n, source))
        .transpose()?
        .map(|v| v as f32);
    Ok(Stmt::GroupDecl {
        span: source_span(node),
        name,
        submix,
        members,
        volume_db,
        pan,
        mute,
        solo,
    })
}

fn walk_send_route(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let src = text(child_field(node, "source")?, source)?.to_owned();
    let ret = text(child_field(node, "return")?, source)?.to_owned();
    let kwargs = named_children(node)
        .into_iter()
        .filter(|c| c.kind() == "kwarg")
        .map(|c| walk_kwarg(c, source))
        .collect::<Result<Vec<_>, _>>()?;
    let mut amount_db: f32 = 0.0;
    let mut mode = SendRouteMode::Post;
    for kw in &kwargs {
        match kw.key.as_str() {
            "amount" => {
                if let Some(v) = expr_to_number(&kw.value) {
                    amount_db = v as f32;
                }
            }
            "mode" => {
                if let Some(name) = expr_to_ident(&kw.value) {
                    mode = match name.as_str() {
                        "pre" | "Pre" => SendRouteMode::Pre,
                        _ => SendRouteMode::Post,
                    };
                }
            }
            _ => {}
        }
    }
    Ok(Stmt::SendRoute {
        span: source_span(node),
        source: src,
        return_name: ret,
        amount_db,
        mode,
    })
}

fn expr_to_number(e: &Expr) -> Option<f64> {
    match e {
        Expr::Number { value, .. } => Some(*value),
        Expr::Unary { op, operand } if op == "-" => expr_to_number(operand).map(|v| -v),
        _ => None,
    }
}

fn expr_to_ident(e: &Expr) -> Option<String> {
    match e {
        Expr::Identifier { name, .. } | Expr::Symbol { name } => Some(name.clone()),
        Expr::StringLit { value } => Some(value.clone()),
        _ => None,
    }
}

fn walk_input(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let port = strip_quotes(text(child_field(node, "port")?, source)?).to_owned();
    let channel = match child_field_optional(node, "channel") {
        Some(n) => {
            let raw: u8 = text(n, source)?
                .parse()
                .map_err(|_| WalkError::UnknownNode {
                    position: "input_decl channel",
                    kind: "integer".to_owned(),
                    byte: n.start_byte(),
                })?;
            Some(raw)
        }
        None => None,
    };
    Ok(Stmt::InputDecl {
        span: source_span(node),
        name,
        port,
        channel,
    })
}

fn walk_performance(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    use crate::ast::{PerformanceControl, PerformanceCv, PerformanceOutput};
    let name = text(child_field(node, "name")?, source)?.to_owned();
    let span = source_span(node);
    if node.kind() == "performance_macro" {
        return Ok(Stmt::PerformanceMacroDecl {
            span,
            name,
            step: text(child_field(node, "step")?, source)?.to_owned(),
            states: child_field_optional(node, "states")
                .map(|node| walk_expr(node, source))
                .transpose()?,
        });
    }
    Ok(Stmt::PerformanceRouteDecl {
        span,
        name,
        source: text(child_field(node, "source")?, source)?.to_owned(),
        controls: children_field(node, "controls")
            .into_iter()
            .filter(Node::is_named)
            .map(|control| {
                let raw = text(child_field(control, "gesture")?, source)?;
                let cv = child_field_optional(control, "cv")
                    .map(|cv| {
                        let channel = child_field(cv, "channel")?;
                        Ok(PerformanceCv {
                            channel: text(channel, source)?.parse().map_err(|_| {
                                WalkError::UnknownNode {
                                    position: "CV input channel",
                                    kind: "integer".to_owned(),
                                    byte: channel.start_byte(),
                                }
                            })?,
                            low: walk_signed_number(child_field(cv, "low")?, source)?,
                            high: walk_signed_number(child_field(cv, "high")?, source)?,
                        })
                    })
                    .transpose()?;
                Ok(PerformanceControl {
                    filter: child_field_optional(control, "filter")
                        .map(|filter| walk_route_filter(filter, source))
                        .transpose()?
                        .unwrap_or(RouteFilter::Any),
                    gesture: raw.trim_start_matches(':').to_owned(),
                    cv,
                    downbeat: child_field_optional(control, "timing").map(|_| true),
                })
            })
            .collect::<Result<_, WalkError>>()?,
        outputs: children_field(node, "outputs")
            .into_iter()
            .filter(Node::is_named)
            .map(|output| {
                Ok(PerformanceOutput {
                    lane: text(child_field(output, "lane")?, source)?.to_owned(),
                    target: walk_route_target(child_field(output, "target")?, source)?,
                })
            })
            .collect::<Result<_, WalkError>>()?,
    })
}

fn walk_route(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    let route_source = text(child_field(node, "source")?, source)?.to_owned();
    let filter = match child_field_optional(node, "filter") {
        Some(f) => walk_route_filter(f, source)?,
        None => RouteFilter::Any,
    };
    let target = walk_route_target(child_field(node, "target")?, source)?;
    Ok(Stmt::RouteDecl {
        span: source_span(node),
        source: route_source,
        filter,
        target,
        mapping: child_field_optional(node, "mapping")
            .map(|mapping| text(mapping, source).map(str::to_owned))
            .transpose()?,
    })
}

fn parse_u8(node: Node<'_>, source: &[u8], position: &'static str) -> Result<u8, WalkError> {
    text(node, source)?
        .parse::<u8>()
        .map_err(|_| WalkError::UnknownNode {
            position,
            kind: "integer".to_owned(),
            byte: node.start_byte(),
        })
}

fn walk_route_filter(node: Node<'_>, source: &[u8]) -> Result<RouteFilter, WalkError> {
    match node.kind() {
        "route_filter_note" => {
            let channel = match child_field_optional(node, "channel") {
                Some(n) => Some(parse_u8(n, source, "route note channel")?),
                None => None,
            };
            let range = match child_field_optional(node, "range") {
                Some(r) => {
                    if r.kind() == "bar_range" {
                        let lo = parse_u8(child_field(r, "start")?, source, "route note range lo")?;
                        let hi = parse_u8(child_field(r, "end")?, source, "route note range hi")?;
                        Some((lo, hi))
                    } else if r.kind() == "integer" {
                        let n = parse_u8(r, source, "route note key")?;
                        Some((n, n))
                    } else {
                        None
                    }
                }
                None => None,
            };
            Ok(RouteFilter::Note { range, channel })
        }
        "route_filter_cc" => {
            let number = parse_u8(child_field(node, "number")?, source, "route cc number")?;
            let channel = match child_field_optional(node, "channel") {
                Some(n) => Some(parse_u8(n, source, "route cc channel")?),
                None => None,
            };
            Ok(RouteFilter::Cc { number, channel })
        }
        other => Err(WalkError::UnknownNode {
            position: "route_filter",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_route_target(node: Node<'_>, source: &[u8]) -> Result<RouteTarget, WalkError> {
    match node.kind() {
        "route_target_param" => {
            let host = text(child_field(node, "host")?, source)?.to_owned();
            let pnode = child_field(node, "param")?;
            let name = if pnode.kind() == "string" {
                strip_quotes(text(pnode, source)?).to_owned()
            } else {
                text(pnode, source)?.to_owned()
            };
            Ok(RouteTarget::Param { host, name })
        }
        "route_target_command" => {
            let raw = text(child_field(node, "name")?, source)?;
            Ok(RouteTarget::Command {
                name: strip_quotes(raw).to_owned(),
            })
        }
        "route_target_scene" => {
            let raw = text(child_field(node, "index")?, source)?;
            let index: usize = raw.parse().map_err(|_| WalkError::UnknownNode {
                position: "route scene index",
                kind: "integer".to_owned(),
                byte: node.start_byte(),
            })?;
            Ok(RouteTarget::Scene { index })
        }
        "route_target_scene_bank" => Ok(RouteTarget::SceneBank {
            scenes: children_field(node, "scenes")
                .into_iter()
                .filter(Node::is_named)
                .map(|name| text(name, source).map(|raw| strip_quotes(raw).to_owned()))
                .collect::<Result<_, _>>()?,
        }),
        "route_target_launch" => {
            let track = strip_quotes(text(child_field(node, "track")?, source)?).to_owned();
            let raw = text(child_field(node, "scene")?, source)?;
            let scene: usize = raw.parse().map_err(|_| WalkError::UnknownNode {
                position: "route launch scene index",
                kind: "integer".to_owned(),
                byte: node.start_byte(),
            })?;
            Ok(RouteTarget::LaunchClip { track, scene })
        }
        "route_target_bus" => {
            let name = text(child_field(node, "name")?, source)?.to_owned();
            Ok(RouteTarget::Bus { name })
        }
        other => Err(WalkError::UnknownNode {
            position: "route_target",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

fn walk_midi_clock(node: Node<'_>, source: &[u8]) -> Result<Stmt, WalkError> {
    // The child is either `midi_clock_role_form` or
    // `midi_clock_setting_form`. Find the first named child of those
    // kinds (the `@midi-clock` literal is anonymous).
    let form = named_children(node)
        .into_iter()
        .find(|c| matches!(c.kind(), "midi_clock_role_form" | "midi_clock_setting_form"))
        .ok_or(WalkError::MissingField {
            kind: "midi_clock_decl".to_owned(),
            field: "body",
        })?;
    let body = match form.kind() {
        "midi_clock_role_form" => {
            let role_text = text(child_field(form, "role")?, source)?;
            let role = match role_text {
                "master" => MidiClockRole::Master,
                "slave" => MidiClockRole::Slave,
                other => {
                    return Err(WalkError::UnknownNode {
                        position: "midi_clock role",
                        kind: other.to_owned(),
                        byte: form.start_byte(),
                    });
                }
            };
            let port_raw = text(child_field(form, "port")?, source)?;
            MidiClockBody::Role {
                role,
                port: strip_quotes(port_raw).to_owned(),
            }
        }
        "midi_clock_setting_form" => {
            let setting = text(child_field(form, "setting")?, source)?.to_owned();
            let value_node = child_field(form, "value")?;
            let raw = text(value_node, source)?;
            match setting.as_str() {
                "send-transport" => {
                    // `value` should be a `midi_clock_toggle`.
                    let enabled = match raw.trim() {
                        "on" => true,
                        "off" => false,
                        other => {
                            return Err(WalkError::UnknownNode {
                                position: "midi_clock send-transport",
                                kind: other.to_owned(),
                                byte: value_node.start_byte(),
                            });
                        }
                    };
                    MidiClockBody::SendTransport { enabled }
                }
                "pll-bandwidth" => {
                    let value = raw.parse::<f64>().map_err(|_| WalkError::UnknownNode {
                        position: "midi_clock pll-bandwidth",
                        kind: raw.to_owned(),
                        byte: value_node.start_byte(),
                    })?;
                    MidiClockBody::PllBandwidth { value }
                }
                "offset-ms" => {
                    let value = raw.parse::<f64>().map_err(|_| WalkError::UnknownNode {
                        position: "midi_clock offset-ms",
                        kind: raw.to_owned(),
                        byte: value_node.start_byte(),
                    })?;
                    MidiClockBody::OffsetMs { value }
                }
                other => {
                    return Err(WalkError::UnknownNode {
                        position: "midi_clock setting",
                        kind: other.to_owned(),
                        byte: form.start_byte(),
                    });
                }
            }
        }
        other => {
            return Err(WalkError::UnknownNode {
                position: "midi_clock body",
                kind: other.to_owned(),
                byte: form.start_byte(),
            });
        }
    };
    Ok(Stmt::MidiClockDecl {
        span: source_span(node),
        body,
    })
}

fn walk_sort_expr(node: Node<'_>, source: &[u8]) -> Result<SortExpr, WalkError> {
    match node.kind() {
        "identifier" => Ok(SortExpr::Identifier {
            name: text(node, source)?.to_owned(),
        }),
        "qualified_ident" => {
            let parts = qualified_path(node, source)?;
            Ok(SortExpr::Qualified { parts })
        }
        "sort_index" => {
            let base_node = child_field(node, "base")?;
            let base = if base_node.kind() == "qualified_ident" {
                qualified_path(base_node, source)?
            } else {
                vec![text(base_node, source)?.to_owned()]
            };
            let params = children_field(node, "params")
                .into_iter()
                .filter(Node::is_named)
                .map(|c| walk_sort_expr(c, source))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(SortExpr::Index { base, params })
        }
        other => Err(WalkError::UnknownNode {
            position: "sort_expr",
            kind: other.to_owned(),
            byte: node.start_byte(),
        }),
    }
}

/// Walk a tree-sitter `Tree` over the given UTF-8 `source` into a typed
/// [`Program`].
pub fn walk(tree: &Tree, source: &[u8]) -> Result<Program, WalkError> {
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    check_tree_depth(tree.root_node(), WASM_DEPTH_LIMIT)?;
    walk_program(tree, source)
}

fn walk_program(tree: &Tree, source: &[u8]) -> Result<Program, WalkError> {
    let root = tree.root_node();
    let mut statements = Vec::with_capacity(root.named_child_count());
    for child in named_children(root) {
        statements.push(walk_stmt(child, source)?);
    }
    Ok(Program { statements })
}

pub(crate) fn walk_complete_statements(tree: &Tree, source: &[u8]) -> Program {
    let statements = named_children(tree.root_node())
        .into_iter()
        .filter(|node| !node.has_error())
        .filter_map(|node| {
            #[cfg(all(target_family = "wasm", target_os = "unknown"))]
            check_tree_depth(node, WASM_DEPTH_LIMIT).ok()?;
            walk_stmt(node, source).ok()
        })
        .collect();
    Program { statements }
}

/// Convenience: parse `source` with the bundled neume grammar and walk
/// the resulting tree.
///
/// Errors with [`WalkError::SyntaxError`] if tree-sitter recovered from
/// a syntax error but left an `ERROR` or `MISSING` node in the tree.
pub fn parse(source: &str) -> Result<Program, WalkError> {
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    {
        // Larger native scores get a dedicated stack for the recursive AST walk.
        const LARGE_SOURCE_BYTES: usize = 16 * 1024;
        const PARSE_STACK_BYTES: usize = 8 * 1024 * 1024;
        if source.len() >= LARGE_SOURCE_BYTES {
            let owned = source.to_owned();
            return std::thread::Builder::new()
                .name("neume-parse".to_owned())
                .stack_size(PARSE_STACK_BYTES)
                .spawn(move || parse_impl(&owned))
                .map_err(|_| WalkError::ParseFailed)?
                .join()
                .map_err(|_| WalkError::ParseFailed)?;
        }
    }
    parse_impl(source)
}

fn parse_impl(source: &str) -> Result<Program, WalkError> {
    // Empty / whitespace-only sources are syntactically the empty
    // program. The neume tree-sitter grammar's external scanner
    // can stall on empty input. The editor frequently sees this case
    // while a buffer is being replaced.
    if source.trim().is_empty() {
        return Ok(Program::default());
    }
    let mut parser = Parser::new();
    parser
        .set_language(&neume_grammar::LANGUAGE.into())
        .map_err(|_| WalkError::LanguageInstall)?;
    let tree = parse_tree_with_budget(&mut parser, source)?;
    if let Some(err) = first_error(tree.root_node()) {
        let start = err.start_byte();
        let end = err.end_byte().min(start + 60).min(source.len());
        let snippet = source.get(start..end).unwrap_or("").to_owned();
        return Err(WalkError::SyntaxError {
            byte: start,
            snippet,
        });
    }
    walk_program(&tree, source.as_bytes())
}

// These limits apply before the WASM host enters a recursive AST or
// highlight walk. The work cap does not depend on a clock or threads.
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
const WASM_PROGRESS_LIMIT: u32 = 20_000;
// The unoptimized recursive AST walker needs a substantial frame per
// expression. This ceiling leaves stack space on the default freestanding
// linker configuration, including when callers pass an external Tree.
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
const WASM_DEPTH_LIMIT: u32 = 19;

pub(crate) fn parse_tree_with_budget(parser: &mut Parser, source: &str) -> Result<Tree, WalkError> {
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    {
        let tree = parse_tree_with_work_limit(parser, source, WASM_PROGRESS_LIMIT)?;
        check_tree_depth(tree.root_node(), WASM_DEPTH_LIMIT)?;
        Ok(tree)
    }

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        let mut progress = |_: &ParseState| {
            if std::time::Instant::now() >= deadline {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        parse_tree_with_progress(parser, source, &mut progress).ok_or(WalkError::ParseFailed)
    }
}

fn parse_tree_with_progress(
    parser: &mut Parser,
    source: &str,
    progress: &mut impl FnMut(&ParseState) -> ControlFlow<()>,
) -> Option<Tree> {
    let options = ParseOptions::new().progress_callback(progress);
    parser.parse_with_options(
        &mut |off, _pos| &source.as_bytes()[off..],
        None,
        Some(options),
    )
}

pub(crate) fn parse_tree_with_work_limit(
    parser: &mut Parser,
    source: &str,
    limit: u32,
) -> Result<Tree, WalkError> {
    let mut remaining = limit;
    let mut progress = |_: &ParseState| {
        remaining = remaining.saturating_sub(1);
        if remaining == 0 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let tree = parse_tree_with_progress(parser, source, &mut progress);
    let missing = if remaining == 0 {
        WalkError::ParseWorkLimit { limit }
    } else {
        WalkError::ParseFailed
    };
    tree.ok_or(missing)
}

#[cfg(any(test, all(target_family = "wasm", target_os = "unknown")))]
fn check_tree_depth(root: Node<'_>, limit: u32) -> Result<(), WalkError> {
    if let Some((node, _)) = preorder(root).find(|(_, depth)| *depth > limit) {
        return Err(WalkError::SyntaxDepthLimit {
            limit,
            byte: node.start_byte(),
        });
    }
    Ok(())
}

fn preorder(root: Node<'_>) -> impl Iterator<Item = (Node<'_>, u32)> {
    let mut cursor = root.walk();
    let mut finished = false;
    std::iter::from_fn(move || {
        if finished {
            return None;
        }
        let next = (cursor.node(), cursor.depth());
        if !cursor.goto_first_child() {
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    finished = true;
                    break;
                }
            }
        }
        Some(next)
    })
}

pub(crate) fn first_error(node: Node<'_>) -> Option<Node<'_>> {
    preorder(node)
        .map(|(node, _)| node)
        .find(|node| node.is_error() || node.is_missing() || node.kind() == "ERROR")
}

/// Yield every ERROR node in `tree`, in source order.
pub fn errors(tree: &Tree) -> Vec<Node<'_>> {
    preorder(tree.root_node())
        .map(|(node, _)| node)
        .filter(|node| node.is_error() || node.kind() == "ERROR")
        .collect()
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests {
    use super::*;
    use crate::ast::{
        BusBody, DoStmt, Expr, MacroBody, MatchPattern, ModSource, SectionUnit, SectionVoices,
        Stmt, TransformBody, ZoomSelector,
    };
    use neume_bus::PortKind;

    #[test]
    fn walk_rejects_a_tree_whose_byte_ranges_outlive_its_source() {
        let mut parser = Parser::new();
        parser
            .set_language(&neume_grammar::LANGUAGE.into())
            .unwrap();
        let tree = parse_tree_with_budget(&mut parser, "let note = \"60\"\n").unwrap();
        let error = walk(&tree, b"let").unwrap_err();
        assert!(matches!(
            error,
            WalkError::InvalidSourceRange {
                source_bytes: 3,
                ..
            }
        ));
        let diagnostic = crate::diagnostic::Diagnostic::from_walk_error(&error, "let", "score.neu");
        assert_eq!(diagnostic.code.0, "E_PARSE");
    }

    #[test]
    fn deterministic_work_limit_returns_a_typed_cancelled_parse() {
        let source = include_str!("../../../examples/compositions/microhouse_d_dorian.neu");
        let mut parser = Parser::new();
        parser
            .set_language(&neume_grammar::LANGUAGE.into())
            .unwrap();
        let error = parse_tree_with_work_limit(&mut parser, source, 1).unwrap_err();
        assert!(matches!(error, WalkError::ParseWorkLimit { limit: 1 }));
        let diagnostic =
            crate::diagnostic::Diagnostic::from_walk_error(&error, source, "score.neu");
        assert_eq!(diagnostic.code.0, "E_PARSE_LIMIT");
    }

    #[test]
    fn depth_limit_reports_the_first_source_node_beyond_the_bound() {
        let source = "voice phrase on default = \"60\" >> \"64\"\n";
        let mut parser = Parser::new();
        parser
            .set_language(&neume_grammar::LANGUAGE.into())
            .unwrap();
        let tree = parse_tree_with_budget(&mut parser, source).unwrap();
        check_tree_depth(tree.root_node(), 32).unwrap();
        let error = check_tree_depth(tree.root_node(), 1).unwrap_err();
        assert!(matches!(
            error,
            WalkError::SyntaxDepthLimit { limit: 1, byte: 0 }
        ));
        let diagnostic =
            crate::diagnostic::Diagnostic::from_walk_error(&error, source, "score.neu");
        assert_eq!(diagnostic.code.0, "E_PARSE_LIMIT");
    }

    fn first_stmt(src: &str) -> Stmt {
        let prog = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
        assert!(!prog.statements.is_empty(), "empty program for {src:?}");
        prog.statements.into_iter().next().unwrap()
    }

    fn first_let_value(src: &str) -> Expr {
        match first_stmt(src) {
            Stmt::LetDecl { value, .. } => value,
            other => panic!("expected LetDecl, got {other:?}"),
        }
    }

    fn span_text(source: &str, span: Span) -> &str {
        &source[span.start as usize..span.end as usize]
    }

    #[test]
    fn spans_populated_from_walk() {
        let source = "let shaped = Point { x=seed }\nlet voiced = seed |> humanize(4)\n";
        let program = parse(source).expect("parse span fixture");
        assert_eq!(program.statements.len(), 2);
        assert!(
            program
                .statements
                .iter()
                .all(|statement| !statement.span().is_empty())
        );
        assert_eq!(
            span_text(source, program.statements[0].span()),
            "let shaped = Point { x=seed }"
        );
        assert_eq!(
            span_text(source, program.statements[1].span()),
            "let voiced = seed |> humanize(4)"
        );

        let Stmt::LetDecl {
            value:
                Expr::RecordExpr {
                    fields,
                    span: record_span,
                    ..
                },
            ..
        } = &program.statements[0]
        else {
            panic!("expected record expression");
        };
        assert_eq!(span_text(source, *record_span), "Point { x=seed }");
        let Expr::Identifier {
            span: field_span, ..
        } = &fields[0].value
        else {
            panic!("expected identifier-valued record field");
        };
        assert_eq!(span_text(source, *field_span), "seed");

        let Stmt::LetDecl {
            value:
                Expr::Pipe {
                    left,
                    right,
                    span: pipe_span,
                },
            ..
        } = &program.statements[1]
        else {
            panic!("expected pipe expression");
        };
        assert_eq!(span_text(source, *pipe_span), "seed |> humanize(4)");
        assert_eq!(
            span_text(source, left.span().expect("left identifier span")),
            "seed"
        );
        assert_eq!(
            span_text(source, right.span().expect("right call span")),
            "humanize(4)"
        );
    }

    // ===== Stmt::Directive =====

    // ===== Stmt::TempoEvent =====

    #[test]
    fn tempo_event_set_at_bar() {
        let stmt = first_stmt("tempo at bar 8 = 120\n");
        let Stmt::TempoEvent { at_bar, kind, .. } = stmt else {
            panic!("expected TempoEvent, got something else");
        };
        assert!((at_bar - 8.0).abs() < 1e-9);
        let crate::ast::TempoKind::Set { bpm } = kind else {
            panic!("expected Set");
        };
        assert!((bpm - 120.0).abs() < 1e-9);
    }

    #[test]
    fn tempo_event_ramp_at_bar_with_curve() {
        let stmt = first_stmt("tempo at bar 16 ramp to 160 over 4 bars curve 'ease-out'\n");
        let Stmt::TempoEvent { at_bar, kind, .. } = stmt else {
            panic!("expected TempoEvent");
        };
        assert!((at_bar - 16.0).abs() < 1e-9);
        let crate::ast::TempoKind::Ramp {
            from_bpm,
            target_bpm,
            over_bars,
            curve,
        } = kind
        else {
            panic!("expected Ramp");
        };
        assert!(from_bpm.is_none());
        assert!((target_bpm - 160.0).abs() < 1e-9);
        assert!((over_bars - 4.0).abs() < 1e-9);
        assert_eq!(curve, crate::ast::TempoCurve::EaseOut);
    }

    #[test]
    fn tempo_directive_from_to_over() {
        let stmt = first_stmt("@tempo from 92 to 140 over 16 bars\n");
        let Stmt::TempoEvent { at_bar, kind, .. } = stmt else {
            panic!("expected TempoEvent");
        };
        assert_eq!(at_bar.abs().to_bits(), 0);
        let crate::ast::TempoKind::Ramp {
            from_bpm,
            target_bpm,
            over_bars,
            curve,
        } = kind
        else {
            panic!("expected Ramp");
        };
        assert_eq!(from_bpm, Some(92.0));
        assert!((target_bpm - 140.0).abs() < 1e-9);
        assert!((over_bars - 16.0).abs() < 1e-9);
        assert_eq!(curve, crate::ast::TempoCurve::Linear);
    }

    #[test]
    fn tempo_directive_curve_first_form() {
        let stmt = first_stmt("@tempo curve 'ease-in-out' from 92 to 140 over 16 bars\n");
        let Stmt::TempoEvent { kind, .. } = stmt else {
            panic!("expected TempoEvent");
        };
        let crate::ast::TempoKind::Ramp { curve, .. } = kind else {
            panic!("expected Ramp");
        };
        assert_eq!(curve, crate::ast::TempoCurve::EaseInOut);
    }

    #[test]
    fn tempo_event_round_trips_through_unparse() {
        let src = "tempo at bar 8 = 120\ntempo at bar 16 ramp to 160 over 4 bars curve 'ease-out'\n@tempo from 92 to 140 over 16 bars\n";
        let prog = parse(src).expect("parse");
        let unparsed = crate::unparse::unparse(&prog);
        let prog2 = parse(&unparsed).expect("parse2");
        assert_eq!(
            prog.statements, prog2.statements,
            "round-trip mismatch\nsrc:\n{src}\nun:\n{unparsed}"
        );
    }

    #[test]
    fn directive_bpm() {
        assert!(matches!(
            first_stmt("@bpm 128\n"),
            Stmt::Directive { name, .. } if name == "@bpm"
        ));
    }

    #[test]
    fn directive_key() {
        assert!(matches!(
            first_stmt("@key 'C'\n"),
            Stmt::Directive { name, .. } if name == "@key"
        ));
    }

    #[test]
    fn directive_scale() {
        assert!(matches!(
            first_stmt("@scale minor\n"),
            Stmt::Directive { name, .. } if name == "@scale"
        ));
    }

    #[test]
    fn directive_meter() {
        assert!(matches!(
            first_stmt("@meter 4/4\n"),
            Stmt::Directive { name, .. } if name == "@meter"
        ));
    }

    #[test]
    fn directive_additive_meter_preserves_groups() {
        let Stmt::Directive { name, value, .. } = first_stmt("@meter 2+2+3/8\n") else {
            panic!("expected directive");
        };
        assert_eq!(name, "@meter");
        assert_eq!(crate::unparse::unparse_expr(&value), "(2 + 2 + 3) / 8");
    }

    #[test]
    fn additive_meter_syntax_does_not_change_expression_precedence() {
        let expr = first_let_value("let x = 2+2+3/8\n");
        let Expr::BinOp { op, left, right } = expr else {
            panic!("expected outer addition");
        };
        assert_eq!(op, "+");
        assert!(matches!(*left, Expr::BinOp { ref op, .. } if op == "+"));
        assert!(matches!(
            *right,
            Expr::Fraction {
                numerator: 3,
                denominator: 8
            }
        ));
    }

    #[test]
    fn directive_cycle() {
        assert!(matches!(
            first_stmt("@cycle carnatic_adi\n"),
            Stmt::Directive { name, .. } if name == "@cycle"
        ));
    }

    #[test]
    fn directive_seed() {
        assert!(matches!(
            first_stmt("@seed 42\n"),
            Stmt::Directive { name, .. } if name == "@seed"
        ));
    }

    #[test]
    fn directive_swing() {
        assert!(matches!(
            first_stmt("@swing 0.5\n"),
            Stmt::Directive { name, .. } if name == "@swing"
        ));
    }

    #[test]
    fn directive_root() {
        assert!(matches!(
            first_stmt("@root C\n"),
            Stmt::Directive { name, .. } if name == "@root"
        ));
    }

    #[test]
    fn directive_title() {
        assert!(matches!(
            first_stmt("@title 'Hello'\n"),
            Stmt::Directive { name, .. } if name == "@title"
        ));
    }

    #[test]
    fn directive_composer() {
        assert!(matches!(
            first_stmt("@composer 'Bach'\n"),
            Stmt::Directive { name, .. } if name == "@composer"
        ));
    }

    #[test]
    fn directive_album() {
        assert!(matches!(
            first_stmt("@album 'Greatest Hits'\n"),
            Stmt::Directive { name, .. } if name == "@album"
        ));
    }

    #[test]
    fn directive_ppq() {
        assert!(matches!(
            first_stmt("@ppq 480\n"),
            Stmt::Directive { name, .. } if name == "@ppq"
        ));
    }

    #[test]
    fn directive_bars() {
        assert!(matches!(
            first_stmt("@bars 4\n"),
            Stmt::Directive { name, .. } if name == "@bars"
        ));
    }

    // ===== Stmt::BusDecl (one per PortKind, plus projection) =====

    #[test]
    fn bus_decl_midi() {
        let s = first_stmt("bus drums : midi 'IAC'\n");
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        assert!(matches!(
            body,
            BusBody::Target(t) if t.kind == PortKind::Midi
        ));
    }

    #[test]
    fn bus_decl_osc() {
        let s = first_stmt("bus sc : osc '/synth'\n");
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        assert!(matches!(
            body,
            BusBody::Target(t) if t.kind == PortKind::Osc
        ));
    }

    #[test]
    fn bus_decl_device() {
        let s = first_stmt("bus dt : device 'Elektron/Digitakt'\n");
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        assert!(matches!(
            body,
            BusBody::Target(t) if t.kind == PortKind::Device
        ));
    }

    #[test]
    fn bus_decl_cv() {
        let s = first_stmt("bus modular : cv pin1\n");
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        assert!(matches!(
            body,
            BusBody::Target(t) if t.kind == PortKind::Cv
        ));
    }

    #[test]
    fn bus_decl_audio() {
        let s = first_stmt("bus speakers : audio 'main'\n");
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        assert!(matches!(
            body,
            BusBody::Target(t) if t.kind == PortKind::Audio && t.value == "main"
        ));
    }

    #[test]
    fn bus_decl_synth() {
        let s = first_stmt("bus lead : synth 'epiano'\n");
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        assert!(matches!(
            body,
            BusBody::Target(t) if t.kind == PortKind::Synth
        ));
    }

    #[test]
    fn bus_decl_vst3_with_plugin_and_preset() {
        let s = first_stmt(
            "bus prophet : vst3 'p.vst3' plugin 'Prophet-5 V' preset '/tmp/x.vstpreset'\n",
        );
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        match body {
            BusBody::Target(t) => {
                assert_eq!(t.kind, PortKind::Vst3);
                assert_eq!(t.value, "p.vst3");
                assert_eq!(t.plugin.as_deref(), Some("Prophet-5 V"));
                assert_eq!(t.preset.as_deref(), Some("/tmp/x.vstpreset"));
            }
            _ => panic!("expected target"),
        }
    }

    #[test]
    fn bus_decl_clap_with_preset_only() {
        let s = first_stmt("bus c : clap 'c.clap' preset 'patches/a.clap-preset'\n");
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        match body {
            BusBody::Target(t) => {
                assert_eq!(t.kind, PortKind::Clap);
                assert!(t.plugin.is_none());
                assert_eq!(t.preset.as_deref(), Some("patches/a.clap-preset"));
            }
            _ => panic!("expected target"),
        }
    }

    #[test]
    fn bus_decl_projection() {
        let s = first_stmt("bus mix = output |> reverb(decay=2.0)\n");
        let Stmt::BusDecl { body, .. } = s else {
            panic!("expected BusDecl");
        };
        assert!(matches!(body, BusBody::Projection(_)));
    }

    // ===== Stmt::VoiceDecl =====

    #[test]
    fn voice_decl() {
        assert!(matches!(
            first_stmt("voice kick on drums = \"bd ~\"\n"),
            Stmt::VoiceDecl { name, bus, .. } if name == "kick" && bus == "drums"
        ));
    }

    // ===== Stmt::LetDecl =====

    #[test]
    fn let_decl() {
        assert!(matches!(
            first_stmt("let x = 1\n"),
            Stmt::LetDecl { name, .. } if name == "x"
        ));
    }

    #[test]
    fn markov_declarations_lower_to_value_level_calls() {
        let estimated = first_stmt("markov mel order 2 over :pitch from voice bass\n");
        assert!(matches!(
            estimated,
            Stmt::LetDecl {
                name,
                value: Expr::Call { func, .. },
                ..
            } if name == "mel" && func == "markov_estimate"
        ));

        let inline = first_stmt(
            "markov drums order 1 { \"k\": { \"k\": 1, \"s\": 3 }, \"s\": { \"k\": 2 } }\n",
        );
        assert!(matches!(
            inline,
            Stmt::LetDecl {
                name,
                value: Expr::Call { func, .. },
                ..
            } if name == "drums" && func == "markov_inline"
        ));
    }

    #[test]
    fn markov_realization_surface_lowers_to_calls() {
        assert!(matches!(
            first_stmt("voice lead on synth = unfold mel from [60, 62] for 32 steps\n"),
            Stmt::VoiceDecl {
                body: Expr::Call { func, .. },
                ..
            } if func == "markov_unfold"
        ));
        assert!(matches!(
            first_stmt("voice lead on synth = stream mel from [60, 62]\n"),
            Stmt::VoiceDecl {
                body: Expr::Call { func, .. },
                ..
            } if func == "markov_stream"
        ));
    }

    #[test]
    fn sieve_island_lowers_without_pattern_operator_collisions() {
        let statement = first_stmt("let s = sieve (3@0 | 4@1) & ~(12@5)\n");
        assert!(matches!(
            statement,
            Stmt::LetDecl {
                value: Expr::Call { ref func, .. },
                ..
            } if func == "sieve_intersection"
        ));

        let statement = first_stmt("voice drums on kit = rhythm sieve (3@0 | 4@1) on 1/16\n");
        assert!(matches!(
            statement,
            Stmt::VoiceDecl {
                body: Expr::Call { ref func, .. },
                ..
            } if func == "sieve_rhythm"
        ));
    }

    // ===== Stmt::TransformDecl =====

    #[test]
    fn transform_decl_short() {
        let s = first_stmt("transform l = expr\n");
        let Stmt::TransformDecl { body, .. } = s else {
            panic!("expected TransformDecl");
        };
        assert!(matches!(body, TransformBody::Short { .. }));
    }

    #[test]
    fn transform_decl_long() {
        let src = "transform l : raga -> diatonic where\n    ra1 \u{21A6} C\n";
        let s = first_stmt(src);
        let Stmt::TransformDecl { body, .. } = s else {
            panic!("expected TransformDecl");
        };
        assert!(matches!(body, TransformBody::Long { .. }));
    }

    #[test]
    fn old_lens_keyword_is_rejected_without_a_compatibility_alias() {
        let error = parse("lens old_name = expr\n").unwrap_err();
        assert!(
            error.to_string().contains("syntax"),
            "unexpected diagnostic: {error}"
        );
    }

    // ===== Stmt::ConstraintDecl =====

    #[test]
    fn constraint_decl() {
        assert!(matches!(
            first_stmt("constraint c(a, b) = body\n"),
            Stmt::ConstraintDecl { name, .. } if name == "c"
        ));
    }

    // ===== Stmt::MacroDecl =====

    #[test]
    fn macro_decl_expr_body() {
        let s = first_stmt("macro fade(speed) = body\n");
        let Stmt::MacroDecl { body, .. } = s else {
            panic!("expected MacroDecl");
        };
        assert!(matches!(body, MacroBody::Expr { .. }));
    }

    // ===== Stmt::ModuleDecl =====

    #[test]
    fn module_decl() {
        assert!(matches!(
            first_stmt("module M where\n    let x = 1\n"),
            Stmt::ModuleDecl { name, .. } if name == "M"
        ));
    }

    // ===== Stmt::ImportDecl =====

    #[test]
    fn import_decl_plain() {
        assert!(matches!(
            first_stmt("import 'genres/techno'\n"),
            Stmt::ImportDecl { source, alias, .. } if source == "genres/techno" && alias.is_empty()
        ));
    }

    #[test]
    fn import_decl_with_alias() {
        assert!(matches!(
            first_stmt("import 'genres/techno' as techno\n"),
            Stmt::ImportDecl { alias, .. } if alias == "techno"
        ));
    }

    // ===== Stmt::ExportDecl =====

    #[test]
    fn export_decl() {
        let s = first_stmt("export a, b, c\n");
        let Stmt::ExportDecl { names, .. } = s else {
            panic!("expected ExportDecl");
        };
        assert_eq!(names, vec!["a", "b", "c"]);
    }

    #[test]
    fn package_use_signature_and_generic_value_parse() {
        let program = parse(
            "use org.example.tonal as tonal exposing [chord, invert]\nchanges : List[tonal.Chord]\nchanges = [tonal.chord(root=:c)]\n",
        )
        .unwrap();
        assert!(matches!(
            &program.statements[0],
            Stmt::UseDecl(PackageUse {
                alias,
                exposing,
                ..
            }) if alias == "tonal"
                && exposing.iter().map(String::as_str).eq(["chord", "invert"])
        ));
        assert!(matches!(
            &program.statements[1],
            Stmt::TypeSignatureDecl { name, .. } if name == "changes"
        ));
        assert!(matches!(
            &program.statements[2],
            Stmt::ValueDecl { name, .. } if name == "changes"
        ));
    }

    // ===== Stmt::CueDecl =====

    #[test]
    fn cue_decl() {
        assert!(matches!(
            first_stmt("cue 'drop' = trigger\n"),
            Stmt::CueDecl { name, .. } if name == "drop"
        ));
    }

    // ===== Stmt::OnCueDecl =====

    #[test]
    fn on_cue_decl() {
        assert!(matches!(
            first_stmt("on cue 'drop' : body\n"),
            Stmt::OnCueDecl { name, .. } if name == "drop"
        ));
    }

    // ===== Stmt::ModDecl (each ModSource variant) =====

    #[test]
    fn mod_decl_lfo() {
        let s = first_stmt("mod wob = lfo rate=2\n");
        let Stmt::ModDecl { source, .. } = s else {
            panic!("expected ModDecl");
        };
        assert!(matches!(source, ModSource::Lfo { .. }));
    }

    #[test]
    fn mod_decl_env() {
        let s = first_stmt("mod e = env attack=10\n");
        let Stmt::ModDecl { source, .. } = s else {
            panic!("expected ModDecl");
        };
        assert!(matches!(source, ModSource::Env { .. }));
    }

    #[test]
    fn mod_decl_follow() {
        let s = first_stmt("mod f = env.follow x\n");
        let Stmt::ModDecl { source, .. } = s else {
            panic!("expected ModDecl");
        };
        assert!(matches!(source, ModSource::Follow { .. }));
    }

    #[test]
    fn mod_decl_cc() {
        let s = first_stmt("mod mw = cc 1\n");
        let Stmt::ModDecl { source, .. } = s else {
            panic!("expected ModDecl");
        };
        assert!(matches!(source, ModSource::Cc { number: 1 }));
    }

    #[test]
    fn mod_decl_expr() {
        // Bare-expression fall-through: a number literal as the mod source.
        let s = first_stmt("mod x = 0.5\n");
        let Stmt::ModDecl { source, .. } = s else {
            panic!("expected ModDecl");
        };
        assert!(matches!(source, ModSource::Expr { .. }));
    }

    // ===== Stmt::SectionDecl =====

    #[test]
    fn section_decl_bars() {
        let s = first_stmt("section 'A' bars 0..16 voices [kick]\n");
        let Stmt::SectionDecl {
            name, unit, range, ..
        } = s
        else {
            panic!("expected SectionDecl");
        };
        assert_eq!(name, "A");
        assert_eq!(unit, SectionUnit::Bars);
        assert!(range.is_some());
    }

    #[test]
    fn section_decl_with_click_on() {
        let s = first_stmt("section 'A' bars 0..8 voices all click on\n");
        let Stmt::SectionDecl { click, .. } = s else {
            panic!("expected SectionDecl");
        };
        assert_eq!(click, Some(true));
    }

    #[test]
    fn section_decl_with_click_off() {
        let s = first_stmt("section 'silent' bars 8..12 voices all click off\n");
        let Stmt::SectionDecl { click, .. } = s else {
            panic!("expected SectionDecl");
        };
        assert_eq!(click, Some(false));
    }

    #[test]
    fn click_decl_on_with_kwargs() {
        let s = first_stmt(
            "@click on accent_on=1 volume=-12.0 frequency=1000.0 accent_frequency=1500.0\n",
        );
        let Stmt::ClickDecl {
            enabled,
            accent_on,
            volume_db,
            frequency_hz,
            accent_frequency_hz,
            ..
        } = s
        else {
            panic!("expected ClickDecl");
        };
        assert!(enabled);
        assert_eq!(accent_on, 1);
        assert!((volume_db - -12.0).abs() < 1e-3);
        assert!((frequency_hz - 1000.0).abs() < 1e-3);
        assert!((accent_frequency_hz - 1500.0).abs() < 1e-3);
    }

    #[test]
    fn click_decl_off_defaults() {
        let s = first_stmt("@click off\n");
        let Stmt::ClickDecl { enabled, .. } = s else {
            panic!("expected ClickDecl");
        };
        assert!(!enabled);
    }

    #[test]
    fn count_in_decl_parses() {
        let s = first_stmt("@count-in 2 bars\n");
        assert!(matches!(s, Stmt::CountInDecl { bars: 2, .. }));
    }

    #[test]
    fn removed_domain_declarations_are_rejected() {
        assert!(
            parse(
                "harmony 'changes' = [tonal.chord(root=:c, quality=:major), tonal.chord(:d, :minor)]\n"
            )
            .is_err()
        );
        assert!(parse("harmony 'changes' = Cmaj7 Am7\n").is_err());
        assert!(parse("harmony 'changes' : progression ii_v_i start Dm7 seed 42\n").is_err());
    }

    #[test]
    fn section_decl_free() {
        let s = first_stmt("section 'intro' free voices [drone]\n");
        let Stmt::SectionDecl {
            unit,
            range,
            voices,
            ..
        } = s
        else {
            panic!("expected SectionDecl");
        };
        assert_eq!(unit, SectionUnit::Free);
        assert!(range.is_none());
        assert!(matches!(voices, SectionVoices::Named { .. }));
    }

    // ===== Stmt::LoopDecl =====

    #[test]
    fn loop_decl() {
        assert!(matches!(
            first_stmt("loop 'A' voices all\n"),
            Stmt::LoopDecl { name, voices: SectionVoices::All, .. } if name == "A"
        ));
    }

    // ===== Stmt::SceneDecl =====

    #[test]
    fn scene_decl() {
        assert!(matches!(
            first_stmt("scene 'drop' = mute [kick], unmute all\n"),
            Stmt::SceneDecl { name, body, .. } if name == "drop" && body.len() == 2
        ));
    }

    // ===== Stmt::SendDecl =====

    #[test]
    fn send_decl() {
        assert!(matches!(
            first_stmt("send rev : reverb mix=0\n"),
            Stmt::SendDecl { name, .. } if name == "rev"
        ));
    }

    // ===== Stmt::ImprovDecl =====

    #[test]
    fn improv_decl() {
        assert!(matches!(
            first_stmt("improv kernel walk on lead seed 42\n"),
            Stmt::ImprovDecl { kind, voices, .. } if kind == "walk" && voices == vec!["lead".to_owned()]
        ));
    }

    // ===== Stmt::HookDecl =====

    #[test]
    fn hook_decl() {
        let src = "@on_load\n    @bpm 128\n";
        let s = first_stmt(src);
        let Stmt::HookDecl { event, body, .. } = s else {
            panic!("expected HookDecl, got {s:?}");
        };
        assert!(event.starts_with('@'));
        assert!(!body.is_empty());
    }

    // ===== Stmt::ZoomBlock =====

    #[test]
    fn zoom_block() {
        let s = first_stmt("zoom section 'A' where\n    @bpm 128\n");
        let Stmt::ZoomBlock { selector, body, .. } = s else {
            panic!("expected ZoomBlock");
        };
        assert!(matches!(selector, ZoomSelector::Section { .. }));
        assert!(!body.is_empty());
    }

    // ===== Stmt::AlbumDecl =====

    #[test]
    fn album_decl() {
        assert!(matches!(
            first_stmt("album finalcut = expr\n"),
            Stmt::AlbumDecl { name, .. } if name == "finalcut"
        ));
    }

    // ===== Stmt::SurfaceDecl =====

    #[test]
    fn surface_decl() {
        let s = first_stmt("surface launchpad\n    layout grid_8x8\n");
        let Stmt::SurfaceDecl { name, body, .. } = s else {
            panic!("expected SurfaceDecl");
        };
        assert_eq!(name, "launchpad");
        assert!(!body.is_empty());
    }

    // ===== Stmt::MappingDecl =====

    #[test]
    fn mapping_decl() {
        let s = first_stmt("mapping launchpad =\n    pad 5 -> kick\n");
        let Stmt::MappingDecl {
            surface,
            is_bind,
            rules,
            ..
        } = s
        else {
            panic!("expected MappingDecl");
        };
        assert_eq!(surface, "launchpad");
        assert!(!is_bind);
        assert!(!rules.is_empty());
    }

    // ===== Stmt::DeviceDecl =====

    #[test]
    fn device_decl() {
        assert!(matches!(
            first_stmt("device dt = elektron.digitakt { ch=10 }\n"),
            Stmt::DeviceDecl { name, .. } if name == "dt"
        ));
    }

    // ===== Stmt::MidiClockDecl =====

    #[test]
    fn midi_clock_master_role() {
        use crate::ast::{MidiClockBody, MidiClockRole};
        let s = first_stmt("@midi-clock master on 'IAC Driver Bus 1'\n");
        let Stmt::MidiClockDecl { body, .. } = s else {
            panic!("expected MidiClockDecl");
        };
        match body {
            MidiClockBody::Role { role, port } => {
                assert!(matches!(role, MidiClockRole::Master));
                assert_eq!(port, "IAC Driver Bus 1");
            }
            other => panic!("expected Role, got {other:?}"),
        }
    }

    #[test]
    fn midi_clock_slave_role() {
        use crate::ast::{MidiClockBody, MidiClockRole};
        let s = first_stmt("@midi-clock slave on 'Octatrack MIDI'\n");
        let Stmt::MidiClockDecl { body, .. } = s else {
            panic!("expected MidiClockDecl");
        };
        match body {
            MidiClockBody::Role { role, port } => {
                assert!(matches!(role, MidiClockRole::Slave));
                assert_eq!(port, "Octatrack MIDI");
            }
            other => panic!("expected Role, got {other:?}"),
        }
    }

    #[test]
    fn midi_clock_send_transport_on() {
        use crate::ast::MidiClockBody;
        let s = first_stmt("@midi-clock send-transport on\n");
        let Stmt::MidiClockDecl { body, .. } = s else {
            panic!("expected MidiClockDecl");
        };
        assert!(matches!(
            body,
            MidiClockBody::SendTransport { enabled: true }
        ));
    }

    #[test]
    fn midi_clock_send_transport_off() {
        use crate::ast::MidiClockBody;
        let s = first_stmt("@midi-clock send-transport off\n");
        let Stmt::MidiClockDecl { body, .. } = s else {
            panic!("expected MidiClockDecl");
        };
        assert!(matches!(
            body,
            MidiClockBody::SendTransport { enabled: false }
        ));
    }

    #[test]
    fn midi_clock_pll_bandwidth() {
        use crate::ast::MidiClockBody;
        let s = first_stmt("@midi-clock pll-bandwidth 0.1\n");
        let Stmt::MidiClockDecl { body, .. } = s else {
            panic!("expected MidiClockDecl");
        };
        match body {
            MidiClockBody::PllBandwidth { value } => {
                assert!((value - 0.1).abs() < 1e-9);
            }
            other => panic!("expected PllBandwidth, got {other:?}"),
        }
    }

    #[test]
    fn midi_clock_offset_ms() {
        use crate::ast::MidiClockBody;
        let s = first_stmt("@midi-clock offset-ms 3.5\n");
        let Stmt::MidiClockDecl { body, .. } = s else {
            panic!("expected MidiClockDecl");
        };
        match body {
            MidiClockBody::OffsetMs { value } => {
                assert!((value - 3.5).abs() < 1e-9);
            }
            other => panic!("expected OffsetMs, got {other:?}"),
        }
    }

    // =======================================================
    // ===== Expr variants (driven through `let x = EXPR`) =====
    // =======================================================

    #[test]
    fn expr_mini_string() {
        assert!(matches!(
            first_let_value("let x = \"bd ~\"\n"),
            Expr::MiniString { .. }
        ));
    }

    #[test]
    fn expr_solve_template() {
        let statement = first_stmt(
            "voice lead on synth = solve { slots 4 of '?d'; where [all_different]; plan lex; seed 7 }\n",
        );
        let Stmt::VoiceDecl { body, .. } = statement else {
            panic!("expected voice declaration");
        };
        assert!(matches!(
            body,
            Expr::Solve {
                slots: 4,
                hole: SolveHole::Degree,
                constraints,
                plan,
                seed: 7,
                objective: None,
                live: None,
            } if constraints == ["all_different"] && plan == "lex"
        ));
    }

    #[test]
    fn expr_solve_refinement_chain() {
        let statement = first_stmt(
            "voice lead on synth = solve chain { level skeleton: slots 4 of '?d' where [all_different], plan lex; level surface: elaborate each 1..4 where [neighbor_within(2)], plan lex; }\n",
        );
        let Stmt::VoiceDecl { body, .. } = statement else {
            panic!("expected voice declaration");
        };
        let Expr::SolveChain { levels } = body else {
            panic!("expected solve chain");
        };
        assert_eq!(levels.len(), 2);
        assert_eq!(levels[0].name, "skeleton");
        assert_eq!(levels[0].constraints, ["all_different"]);
        assert!(matches!(
            levels[0].template,
            SolveChainTemplate::Slots {
                slots: 4,
                hole: SolveHole::Degree
            }
        ));
        assert_eq!(levels[1].name, "surface");
        assert_eq!(levels[1].constraints, ["neighbor_within(2)"]);
        assert!(matches!(
            levels[1].template,
            SolveChainTemplate::ElaborateEach {
                arity_start: 1,
                arity_end: 4
            }
        ));
    }

    #[test]
    fn expr_solve_live_horizon_and_solver_steer() {
        let voice = first_stmt(
            "voice alto on synth = solve { slots 4 of '?'; where [all_different]; plan lex; seed 7 } live horizon 1 bar\n",
        );
        assert!(matches!(
            voice,
            Stmt::VoiceDecl {
                body: Expr::Solve {
                    live: Some(crate::ast::SolveLiveSpec { horizon_bars: 1 }),
                    ..
                },
                ..
            }
        ));

        let cue = first_stmt("on cue 'darker': steer alto post(max_pitch(64))\n");
        assert!(matches!(
            cue,
            Stmt::OnCueDecl {
                body: Expr::Call { func, .. },
                ..
            } if func == "steer"
        ));
    }

    #[test]
    fn expr_gis_pitch_walk_preserves_typed_boundary() {
        let statement = first_stmt(
            "voice bass on synth = walk bass over :twelve_tet from 48 step { -2:1, 0:2, +2:1 } bounds 36..60 reflect every 1/8\n",
        );
        assert!(matches!(
            statement,
            Stmt::VoiceDecl {
                body: Expr::GisWalk {
                    name,
                    space,
                    start: crate::ast::GisWalkValue::Scalar(48),
                    steps,
                    boundary: Some(crate::ast::GisWalkBoundary {
                        lower: 36,
                        upper: 60,
                        kind: crate::ast::GisWalkBoundaryKind::Reflect,
                    }),
                    every: (1, 8),
                },
                ..
            } if name == "bass"
                && space == "twelve_tet"
                && steps == [
                    (crate::ast::GisWalkValue::Scalar(-2), 1),
                    (crate::ast::GisWalkValue::Scalar(0), 2),
                    (crate::ast::GisWalkValue::Scalar(2), 1),
                ]
        ));
    }

    #[test]
    fn expr_solve_minimize_and_optimizer() {
        let statement = first_stmt(
            "voice alto on synth = solve { slots 3 of '?'; where [all_different]; plan lex; seed 0; minimize dist(contour(alto), target [1, 0, 0]) weight 1.0; optimize with anneal(seed: 7) }\n",
        );
        let Stmt::VoiceDecl {
            body:
                Expr::Solve {
                    objective: Some(spec),
                    ..
                },
            ..
        } = statement
        else {
            panic!("expected objective solve expression");
        };
        assert!(matches!(
            spec.objective.terms.as_slice(),
            [ParsedObjectiveTerm {
                feature: crate::objective_solve::ParsedFeature::Contour { voice },
                target: crate::objective_solve::ParsedTarget::Vector(values),
                weight: 1.0,
            }] if voice == "alto" && values == &[1.0, 0.0, 0.0]
        ));
        assert_eq!(spec.optimizer, ParsedOptimizer::anneal(7));
    }

    #[test]
    fn expr_solve_parses_interaction_recipe_term() {
        let statement = first_stmt(
            "voice duo on synth = solve { slots 2 of '?'; where []; plan lex; seed 0; minimize dist(interaction(alto, tenor), recipe 'hocket') weight 1.0; optimize with branch_bound }\n",
        );
        let Stmt::VoiceDecl {
            body:
                Expr::Solve {
                    objective: Some(spec),
                    ..
                },
            ..
        } = statement
        else {
            panic!("expected objective solve expression");
        };
        assert!(matches!(
            spec.objective.terms.as_slice(),
            [ParsedObjectiveTerm {
                feature: crate::objective_solve::ParsedFeature::Interaction {
                    left_voice,
                    right_voice,
                },
                target: crate::objective_solve::ParsedTarget::Recipe(recipe),
                weight: 1.0,
            }] if left_voice == "alto" && right_voice == "tenor" && recipe == "hocket"
        ));
    }

    #[test]
    fn solver_strategy_statement() {
        let statement = first_stmt(
            "solver s = strategy(var: metric_weight_first, val: weighted_random, explore: dfs(backjump: true), seed: 42)\n",
        );
        assert!(matches!(
            statement,
            Stmt::SolverDecl {
                name,
                plan: SearchPlan {
                    var_order: VarOrder::MetricWeightFirst,
                    val_order: ValOrder::WeightedRandom,
                    explore: Explore::Dfs { backjump: true },
                    seed: Some(42),
                },
                ..
            } if name == "s"
        ));
    }

    #[test]
    fn expr_identifier() {
        assert!(matches!(
            first_let_value("let x = foo\n"),
            Expr::Identifier { name, .. } if name == "foo"
        ));
    }

    #[test]
    fn expr_pitch_atom() {
        assert!(matches!(
            first_let_value("let x = C4\n"),
            Expr::PitchAtom { .. }
        ));
    }

    #[test]
    fn expr_number_integer() {
        assert!(matches!(
            first_let_value("let x = 42\n"),
            Expr::Number {
                is_float: false,
                ..
            }
        ));
    }

    #[test]
    fn expr_number_float_with_unit() {
        assert!(matches!(
            first_let_value("let x = 0.5dB\n"),
            Expr::Number { is_float: true, unit, .. } if unit == "dB"
        ));
    }

    #[test]
    fn expr_fraction() {
        assert!(matches!(
            first_let_value("let x = 3/4\n"),
            Expr::Fraction {
                numerator: 3,
                denominator: 4
            }
        ));
    }

    #[test]
    fn expr_symbol() {
        assert!(matches!(
            first_let_value("let x = :tag\n"),
            Expr::Symbol { name } if name == "tag"
        ));
    }

    #[test]
    fn expr_string_lit() {
        assert!(matches!(
            first_let_value("let x = 'hello'\n"),
            Expr::StringLit { value } if value == "hello"
        ));
    }

    #[test]
    fn expr_binop_plus() {
        assert!(matches!(
            first_let_value("let x = a + b\n"),
            Expr::BinOp { op, .. } if op == "+"
        ));
    }

    #[test]
    fn expr_binop_minus() {
        assert!(matches!(
            first_let_value("let x = a - b\n"),
            Expr::BinOp { op, .. } if op == "-"
        ));
    }

    #[test]
    fn expr_binop_times() {
        assert!(matches!(
            first_let_value("let x = a * b\n"),
            Expr::BinOp { op, .. } if op == "*"
        ));
    }

    #[test]
    fn expr_binop_div() {
        assert!(matches!(
            first_let_value("let x = a * c / b\n"),
            // The outer node is the `/` binop in left-assoc parsing.
            Expr::BinOp { op, .. } if op == "/"
        ));
    }

    #[test]
    fn expr_unary() {
        assert!(matches!(
            first_let_value("let x = -a\n"),
            Expr::Unary { .. }
        ));
    }

    #[test]
    fn expr_compose() {
        assert!(matches!(
            first_let_value("let x = a >> b\n"),
            Expr::Compose { .. }
        ));
    }

    #[test]
    fn expr_stack() {
        assert!(matches!(
            first_let_value("let x = a || b\n"),
            Expr::Stack { .. }
        ));
    }

    #[test]
    fn expr_pipe() {
        assert!(matches!(
            first_let_value("let x = a |> b\n"),
            Expr::Pipe { .. }
        ));
    }

    #[test]
    fn expr_call() {
        assert!(matches!(
            first_let_value("let x = f(1, key=2)\n"),
            Expr::Call { func, .. } if func == "f"
        ));
    }

    #[test]
    fn expr_list() {
        assert!(matches!(
            first_let_value("let x = [1, 2, 3]\n"),
            Expr::ListExpr { items } if items.len() == 3
        ));
    }

    #[test]
    fn expr_tuple() {
        assert!(matches!(
            first_let_value("let x = (1, 2, 3)\n"),
            Expr::TupleExpr { items } if items.len() == 3
        ));
    }

    #[test]
    fn expr_qualified_ident() {
        // Qualified ident shows up in contexts where the grammar specifically
        // expects `qualified_ident` (here: quote's `ref` field). Bare
        // `a.b.c` in an expression position parses as `field_expr`.
        let v = first_let_value("let x = quote a.b.c into transform\n");
        let Expr::Quote { path, .. } = v else {
            panic!("expected Quote, got {v:?}");
        };
        assert_eq!(path, vec!["a", "b", "c"]);
    }

    #[test]
    fn expr_if() {
        assert!(matches!(
            first_let_value("let x = if cond then a else b\n"),
            Expr::If { .. }
        ));
    }

    #[test]
    fn expr_let_in() {
        assert!(matches!(
            first_let_value("let x = let y = 1 in y\n"),
            Expr::Let { name, .. } if name == "y"
        ));
    }

    #[test]
    fn expr_match() {
        let v = first_let_value("let x = match s with\n    :a -> 1\n    _ -> 2\n");
        let Expr::Match { cases, .. } = v else {
            panic!("expected Match, got {v:?}");
        };
        assert_eq!(cases.len(), 2);
        assert!(matches!(cases[0].pat, MatchPattern::Symbol { .. }));
        assert!(matches!(cases[1].pat, MatchPattern::Wildcard));
    }

    #[test]
    fn expr_do() {
        // Hidden `_do_stmt` choice exposes its children directly on
        // `do_expr`, so the walker materialises the inner expression as a
        // bare `DoStmt::Expr` rather than re-discovering the `yield`
        // keyword. Either way, the body comes back populated.
        let v = first_let_value("let x = do\n    yield step\n");
        let Expr::Do { body } = v else {
            panic!("expected Do, got {v:?}");
        };
        assert!(!body.is_empty());
        assert!(matches!(
            body[0],
            DoStmt::Yield { .. } | DoStmt::Expr { .. }
        ));
    }

    #[test]
    fn expr_quote() {
        assert!(matches!(
            first_let_value("let x = quote a.b into l\n"),
            Expr::Quote { .. }
        ));
    }

    #[test]
    fn expr_at() {
        assert!(matches!(
            first_let_value("let x = body at section 'A'\n"),
            Expr::At { .. }
        ));
    }

    #[test]
    fn expr_perform() {
        assert!(matches!(
            first_let_value("let x = perform op(a, b)\n"),
            Expr::Perform { op, .. } if op == "op"
        ));
    }

    #[test]
    fn expr_branch() {
        assert!(matches!(
            first_let_value("let x = branch :tag body\n"),
            Expr::Branch { tag, .. } if tag == "tag"
        ));
    }

    #[test]
    fn expr_commit() {
        assert!(matches!(
            first_let_value("let x = commit :tag\n"),
            Expr::Commit { tag } if tag == "tag"
        ));
    }

    #[test]
    fn expr_arc() {
        assert!(matches!(
            first_let_value("let x = arc [p1, p2] curve :sunset\n"),
            Expr::Arc { curve, .. } if curve == "sunset"
        ));
    }

    #[test]
    fn expr_automate() {
        assert!(matches!(
            first_let_value("let x = automate :exp from 200 to 6000 over 8 bars\n"),
            Expr::Automate { curve, unit, .. } if curve == "exp" && unit == "bars"
        ));
    }

    #[test]
    fn expr_loop_forever() {
        assert!(matches!(
            first_let_value("let x = loop forever step\n"),
            Expr::LoopForever { .. }
        ));
    }

    #[test]
    fn expr_cycle() {
        assert!(matches!(
            first_let_value("let x = cycle ostinato\n"),
            Expr::Cycle { .. }
        ));
    }

    #[test]
    fn expr_weighted_choice() {
        assert!(matches!(
            first_let_value("let x = weighted_choice [(0.7, \"a\"), (0.3, \"b\")]\n"),
            Expr::WeightedChoice { items, .. } if items.len() == 2
        ));
    }

    #[test]
    fn expr_weighted_choice_with_explicit_label() {
        assert!(matches!(
            first_let_value("let x = weighted_choice :fills [(1, \"a\"), (1, \"b\")]\n"),
            Expr::WeightedChoice { label: Some(label), .. } if label == "fills"
        ));
    }

    #[test]
    fn distribution_surface_lowers_to_existing_call_abstraction() {
        for (source, expected) in [
            ("let x = dist { 60: 3, 62: 1 }\n", "dist"),
            ("let x = mix [(2, a), (1, b)]\n", "mix"),
            ("let x = condition d by :in_field\n", "condition"),
            ("let x = temper d by 0.5\n", "temper"),
            ("let x = draw d\n", "draw"),
        ] {
            assert!(matches!(
                first_let_value(source),
                Expr::Call { func, .. } if func == expected
            ));
        }
    }

    #[test]
    fn expr_labeled_random_call() {
        assert!(matches!(
            first_let_value("let x = random :fills([\"a\", \"b\"])\n"),
            Expr::Call { func, args, .. }
                if func == "random"
                    && matches!(args.first(), Some(Expr::Symbol { name }) if name == "fills")
        ));
    }

    #[test]
    fn expr_seed_block() {
        assert!(matches!(
            first_let_value("let x = seed :take2 do\n    yield random([\"a\", \"b\"])\n"),
            Expr::Seed { label, body } if label == "take2" && matches!(*body, Expr::Do { .. })
        ));
    }

    #[test]
    fn expr_record() {
        assert!(matches!(
            first_let_value("let x = Point { x=1, y=2 }\n"),
            Expr::RecordExpr { fields, .. } if fields.len() == 2
        ));
    }
}
