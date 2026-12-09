//! Unparse a [`Program`] back to canonical `.neu` source.
//!
//! The unparser aims for round-trip fidelity: `parse(unparse(parse(s)))
//! == parse(s)` for any program `s`. Whitespace and comments are not
//! preserved; canonical output uses a four-space indent style and
//! single-quoted strings.

use neume_bus::PortKind;

use crate::ast::{
    AttrEntry, AttrValue, BindingModifier, BusBody, BusTarget, DoStmt, EffectChain, EventKind,
    Expr, KwArg, MacroBody, MacroControl, MacroParam, MappingRule, MatchPattern, MidiClockBody,
    MidiClockRole, ModSource, Program, RoleVoiceBinding, RouteFilter, RouteTarget, SceneAction,
    SectionUnit, SectionVoices, SendRouteMode, SensorIndex, SensorPat, SortExpr, Stmt,
    SurfaceClause, TempoKind, TransformBody, ZoomSelector,
};

const PITCH_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Indent every line of `s` by four spaces and prefix each line with
/// a newline. Returns "" for an empty `items` list.
fn indent_block<I, S>(items: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = String::new();
    for item in items {
        for line in item.as_ref().lines() {
            out.push('\n');
            if !line.is_empty() {
                out.push_str("    ");
                out.push_str(line);
            }
        }
    }
    out
}

fn format_signed(v: f32) -> String {
    let v = f64::from(v);
    if v.fract() == 0.0 && v.is_finite() {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn format_float(v: f64) -> String {
    // Match Python's `:g` shortest-round-trip-ish style: drop trailing
    // zeros, fall back to a bare integer when the fractional part is
    // empty.
    if v.fract() == 0.0 && v.is_finite() && v.abs() < 1e16 {
        format!("{}.0", v as i64)
    } else {
        let s = format!("{v}");
        if s.contains('.') || s.contains('e') {
            s
        } else {
            format!("{s}.0")
        }
    }
}

fn unparse_optimizer(optimizer: &crate::objective_solve::ParsedOptimizer) -> String {
    use crate::objective_solve::ParsedOptimizer;

    let optional =
        |key: &str, value: Option<String>| value.map(|value| format!(", {key}: {value}"));
    match optimizer {
        ParsedOptimizer::BranchBound => "branch_bound".to_owned(),
        ParsedOptimizer::MinConflicts { seed, max_iters } => format!(
            "min_conflicts(seed: {seed}{})",
            optional("max_iters", max_iters.map(|value| value.to_string())).unwrap_or_default()
        ),
        ParsedOptimizer::Anneal {
            seed,
            initial_temperature,
            cooling_rate,
            iterations,
        } => format!(
            "anneal(seed: {seed}{}{}{})",
            optional("initial_temperature", initial_temperature.map(format_float))
                .unwrap_or_default(),
            optional("cooling_rate", cooling_rate.map(format_float)).unwrap_or_default(),
            optional("iterations", iterations.map(|value| value.to_string())).unwrap_or_default(),
        ),
        ParsedOptimizer::Rejection {
            seed,
            tolerance,
            max_draws,
        } => format!(
            "rejection(seed: {seed}{}{})",
            optional("tolerance", tolerance.map(format_float)).unwrap_or_default(),
            optional("max_draws", max_draws.map(|value| value.to_string())).unwrap_or_default(),
        ),
    }
}

fn midi_to_pitch(midi: i32) -> String {
    let octave = midi.div_euclid(12) - 1;
    let pc = midi.rem_euclid(12) as usize;
    format!("{}{octave}", PITCH_NAMES[pc])
}

/// Operator precedence levels: a higher value binds tighter. These
/// mirror the `PREC` table in crates/neume-grammar/grammar.js one for
/// one, so the unparser parenthesises exactly where the grammar would
/// otherwise re-associate. The grammar reads `a |> b >> c` as
/// `Pipe { a, Compose { b, c } }`, so Compose binds tighter than Pipe,
/// and Stack `||` binds tighter than both.
const PREC_PIPE: u8 = 1;
const PREC_COMPOSE: u8 = 2;
const PREC_STACK: u8 = 3;
const PREC_AND: u8 = 6;
const PREC_EQ: u8 = 7;
const PREC_CMP: u8 = 8;
const PREC_ADD: u8 = 9;
const PREC_MUL: u8 = 10;
const PREC_UNARY: u8 = 11;
const PREC_ATOM: u8 = 100;

/// Precedence level of a [`Expr::BinOp`] operator token, matching the
/// `binop_expr` choice arms in grammar.js. The `||` token is parsed as a
/// parallel-stack `Expr::Stack`, not a binop, so it never reaches here.
fn binop_prec(op: &str) -> u8 {
    match op {
        "&&" => PREC_AND,
        "==" | "!=" => PREC_EQ,
        "<=" | ">=" | "<" | ">" => PREC_CMP,
        "+" | "-" => PREC_ADD,
        _ => PREC_MUL,
    }
}

fn expr_prec(e: &Expr) -> u8 {
    match e {
        Expr::WithInstance { .. } => 0,
        Expr::Pipe { .. } => PREC_PIPE,
        Expr::Compose { .. } => PREC_COMPOSE,
        Expr::Stack { .. } => PREC_STACK,
        Expr::BinOp { op, .. } => binop_prec(op),
        Expr::Unary { .. } => PREC_UNARY,
        _ => PREC_ATOM,
    }
}

/// Render `e`, wrapping it in parentheses when `e`'s precedence is
/// strictly lower than `parent_prec`. Used for the left operand of a
/// left-associative operator, where an equal-precedence child needs no
/// parentheses because the grammar already re-associates leftward.
fn wrap_if_lower(e: &Expr, parent_prec: u8) -> String {
    let inner = unparse_expr(e);
    if expr_prec(e) < parent_prec {
        format!("({inner})")
    } else {
        inner
    }
}

/// Render `e`, wrapping it in parentheses when `e`'s precedence is
/// lower than or equal to `parent_prec`. Used for the right operand of
/// a left-associative operator: at equal precedence the grammar would
/// otherwise fold a right-nested chain into a left-nested one, so the
/// parentheses are required to round-trip.
fn wrap_right(e: &Expr, parent_prec: u8) -> String {
    let inner = unparse_expr(e);
    if expr_prec(e) <= parent_prec {
        format!("({inner})")
    } else {
        inner
    }
}

fn wrap_inline_if_lower(expression: &Expr, parent_prec: u8) -> String {
    let inner = unparse_inline_source(expression);
    if expr_prec(expression) < parent_prec {
        format!("({inner})")
    } else {
        inner
    }
}

fn wrap_inline_right(expression: &Expr, parent_prec: u8) -> String {
    let inner = unparse_inline_source(expression);
    if expr_prec(expression) <= parent_prec {
        format!("({inner})")
    } else {
        inner
    }
}

fn unparse_sieve_core(expression: &Expr) -> Option<String> {
    let Expr::Call {
        func, args, kwargs, ..
    } = expression
    else {
        return None;
    };
    if !kwargs.is_empty() {
        return None;
    }
    match (func.as_str(), args.as_slice()) {
        ("sieve_class", [modulus, shift]) => {
            Some(format!("{}@{}", unparse_expr(modulus), unparse_expr(shift)))
        }
        ("sieve_union", [left, right]) => Some(format!(
            "({} | {})",
            unparse_sieve_core(left)?,
            unparse_sieve_core(right)?
        )),
        ("sieve_intersection", [left, right]) => Some(format!(
            "({} & {})",
            unparse_sieve_core(left)?,
            unparse_sieve_core(right)?
        )),
        ("sieve_complement", [body]) => Some(format!("~({})", unparse_sieve_core(body)?)),
        ("sieve_empty", []) => Some("empty".to_owned()),
        ("sieve_full", []) => Some("full".to_owned()),
        _ => None,
    }
}

/// Unparse a single expression.
pub fn unparse_expr(e: &Expr) -> String {
    match e {
        Expr::Lambda { params, body, .. } => format!(
            "fn ({}) => {}",
            params
                .iter()
                .map(|param| param.annotation.as_ref().map_or_else(
                    || param.name.clone(),
                    |ty| format!("{}: {}", param.name, unparse_type_expr(ty)),
                ))
                .collect::<Vec<_>>()
                .join(", "),
            unparse_expr(body)
        ),
        Expr::Invoke { callee, args, .. } => {
            let head = unparse_expr(callee);
            let args = args.iter().map(unparse_expr).collect::<Vec<_>>().join(", ");
            if matches!(callee.as_ref(), Expr::Call { .. } | Expr::Invoke { .. }) {
                format!("{head}({args})")
            } else {
                format!("({head})({args})")
            }
        }
        Expr::Variant { label, payload, .. } => payload.as_ref().map_or_else(
            || format!("variant :{label}"),
            |value| format!("variant :{label}({})", unparse_expr(value)),
        ),
        Expr::Destructure {
            pat, value, body, ..
        } => format!(
            "let {} = {} in {}",
            unparse_match_pattern(pat),
            unparse_expr(value),
            unparse_expr(body)
        ),
        Expr::WithInstance {
            name,
            interface,
            body,
            ..
        } => {
            format!(
                "with instance {name} : {interface} in {}",
                unparse_expr(body)
            )
        }
        Expr::Hole {
            name, annotation, ..
        } => annotation.as_ref().map_or_else(
            || format!("?{name}"),
            |ty| format!("(?{name}: {})", unparse_type_expr(ty)),
        ),
        Expr::PitchAtom { midi, original } => {
            if original.is_empty() {
                midi_to_pitch(*midi)
            } else {
                original.clone()
            }
        }
        Expr::Number {
            value,
            is_float,
            unit,
        } => {
            let body = if *is_float {
                format_float(*value)
            } else {
                format!("{}", *value as i64)
            };
            if unit.is_empty() {
                body
            } else {
                format!("{body}{unit}")
            }
        }
        Expr::Fraction {
            numerator,
            denominator,
        } => format!("{numerator}/{denominator}"),
        Expr::Symbol { name } => format!(":{name}"),
        Expr::MiniString { source } => format!("\"{source}\""),
        Expr::Solve {
            slots,
            hole,
            constraints,
            plan,
            seed,
            objective,
            live,
        } => {
            let hole = match hole {
                crate::ast::SolveHole::Pitch => "?",
                crate::ast::SolveHole::Degree => "?d",
            };
            let mut source = format!(
                "solve {{ slots {slots} of '{hole}'; where [{}]; plan {plan}; seed {seed} }}",
                constraints.join(", ")
            );
            if let Some(objective) = objective {
                let terms = objective
                    .objective
                    .terms
                    .iter()
                    .map(|term| {
                        let feature_target = match (&term.feature, &term.target) {
                            (
                                crate::objective_solve::ParsedFeature::Interaction {
                                    left_voice,
                                    right_voice,
                                },
                                crate::objective_solve::ParsedTarget::Recipe(recipe),
                            ) => format!(
                                "interaction({left_voice}, {right_voice}), recipe '{recipe}'"
                            ),
                            (
                                crate::objective_solve::ParsedFeature::Contour { voice },
                                crate::objective_solve::ParsedTarget::Vector(values),
                            ) => format!(
                                "contour({voice}), target [{}]",
                                values
                                    .iter()
                                    .map(|value| format_float(*value))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                            _ => "invalid_feature_target".to_owned(),
                        };
                        format!(
                            "dist({feature_target}) weight {}",
                            format_float(term.weight)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" + ");
                let optimizer = unparse_optimizer(&objective.optimizer);
                source.pop();
                if source.ends_with(' ') {
                    source.pop();
                }
                source.push_str(&format!("; minimize {terms}; optimize with {optimizer} }}"));
            }
            if let Some(live) = live {
                source.push_str(&format!(" live horizon {} bar", live.horizon_bars));
            }
            source
        }
        Expr::SolveChain { levels } => {
            let levels = levels
                .iter()
                .map(|level| {
                    let template = match &level.template {
                        crate::ast::SolveChainTemplate::Slots { slots, hole } => {
                            let hole = match hole {
                                crate::ast::SolveHole::Pitch => "?",
                                crate::ast::SolveHole::Degree => "?d",
                            };
                            format!("slots {slots} of '{hole}'")
                        }
                        crate::ast::SolveChainTemplate::ElaborateEach {
                            arity_start,
                            arity_end,
                        } => format!("elaborate each {arity_start}..{arity_end}"),
                    };
                    format!(
                        "level {}: {template} where [{}], plan {};",
                        level.name,
                        level.constraints.join(", "),
                        level.plan,
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            format!("solve chain {{ {levels} }}")
        }
        Expr::GisWalk {
            name,
            space,
            start,
            steps,
            boundary,
            every: (numerator, denominator),
        } => {
            let render_value = |value: &crate::ast::GisWalkValue, explicit_plus: bool| match value {
                crate::ast::GisWalkValue::Scalar(value) if explicit_plus && *value > 0 => {
                    format!("+{value}")
                }
                crate::ast::GisWalkValue::Scalar(value) => value.to_string(),
                crate::ast::GisWalkValue::Coordinates(values) => format!(
                    "[{}]",
                    values
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            let steps = steps
                .iter()
                .map(|(step, weight)| format!("{}:{weight}", render_value(step, true)))
                .collect::<Vec<_>>()
                .join(", ");
            let boundary = boundary.map_or_else(String::new, |boundary| {
                let kind = match boundary.kind {
                    crate::ast::GisWalkBoundaryKind::Reflect => "reflect",
                    crate::ast::GisWalkBoundaryKind::Clamp => "clamp",
                };
                format!(" bounds {}..{} {kind}", boundary.lower, boundary.upper)
            });
            let start = render_value(start, false);
            format!(
                "walk {name} over :{space} from {start} step {{ {steps} }}{boundary} every {numerator}/{denominator}"
            )
        }
        Expr::StringLit { value } => format!("'{value}'"),
        Expr::Identifier { name, .. } => name.clone(),
        // Stack `||` binds tighter than Compose `>>`, which binds
        // tighter than Pipe `|>`. All three are left-associative, so
        // the left operand keeps strict-less wrapping and the right
        // operand takes `<=` wrapping to preserve a right-nested chain.
        Expr::Pipe { left, right, .. } => format!(
            "{} |> {}",
            wrap_inline_if_lower(left, PREC_PIPE),
            wrap_inline_right(right, PREC_PIPE),
        ),
        Expr::Compose { left, right } => format!(
            "{} >> {}",
            wrap_inline_if_lower(left, PREC_COMPOSE),
            wrap_inline_right(right, PREC_COMPOSE),
        ),
        Expr::Stack { left, right } => format!(
            "{} || {}",
            wrap_inline_if_lower(left, PREC_STACK),
            wrap_inline_right(right, PREC_STACK),
        ),
        Expr::BinOp { op, left, right } => {
            let level = binop_prec(op);
            format!(
                "{} {op} {}",
                wrap_if_lower(left, level),
                wrap_right(right, level)
            )
        }
        Expr::Unary { op, operand } => {
            format!("{op}{}", wrap_if_lower(operand, PREC_UNARY))
        }
        Expr::Call {
            func, args, kwargs, ..
        } => {
            if func == "pattern"
                && kwargs.is_empty()
                && args
                    .iter()
                    .all(|arg| matches!(arg, Expr::MiniString { .. }))
            {
                let bars = args.iter().filter_map(|arg| match arg {
                    Expr::MiniString { source } => Some(format!("\"{source}\"")),
                    _ => None,
                });
                return format!("pattern [{}\n]", indent_block(bars));
            }
            if kwargs.is_empty() {
                match (func.as_str(), args.as_slice()) {
                    (
                        "steer",
                        [
                            Expr::Identifier { name: voice, .. },
                            Expr::Call {
                                func: constraint,
                                args: constraint_args,
                                kwargs,
                                ..
                            },
                        ],
                    ) if kwargs.is_empty() => {
                        return format!(
                            "steer {voice} post({constraint}({}))",
                            constraint_args
                                .iter()
                                .map(unparse_expr)
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                    ("dist", entries) => {
                        let parts = entries
                            .iter()
                            .filter_map(|entry| match entry {
                                Expr::TupleExpr { items } if items.len() == 2 => Some(format!(
                                    "{}: {}",
                                    unparse_expr(&items[1]),
                                    unparse_expr(&items[0])
                                )),
                                _ => None,
                            })
                            .collect::<Vec<_>>();
                        if parts.len() == entries.len() {
                            return format!("dist {{ {} }}", parts.join(", "));
                        }
                    }
                    ("mix", [parts]) => return format!("mix {}", unparse_expr(parts)),
                    ("condition", [dist, Expr::Symbol { name }]) => {
                        return format!("condition {} by :{name}", unparse_expr(dist));
                    }
                    ("condition", [dist, sieve]) => {
                        if let Some(sieve) = unparse_sieve_core(sieve) {
                            return format!("condition {} by sieve {sieve}", unparse_expr(dist));
                        }
                    }
                    ("temper", [dist, beta]) => {
                        return format!("temper {} by {}", unparse_expr(dist), unparse_expr(beta));
                    }
                    ("draw", [dist]) => return format!("draw {}", unparse_expr(dist)),
                    ("markov_unfold", [chain, init, steps]) => {
                        return format!(
                            "unfold {} from {} for {} steps",
                            unparse_expr(chain),
                            unparse_expr(init),
                            unparse_expr(steps)
                        );
                    }
                    ("markov_stream", [chain]) => {
                        return format!("stream {}", unparse_expr(chain));
                    }
                    ("markov_stream", [chain, init]) => {
                        return format!(
                            "stream {} from {}",
                            unparse_expr(chain),
                            unparse_expr(init)
                        );
                    }
                    ("sieve_rhythm", [sieve, unit]) => {
                        if let Some(sieve) = unparse_sieve_core(sieve) {
                            return format!("rhythm sieve {sieve} on {}", unparse_expr(unit));
                        }
                    }
                    ("sieve_field", [sieve, carrier]) => {
                        if let Some(sieve) = unparse_sieve_core(sieve) {
                            return format!("field sieve {sieve} on {}", unparse_expr(carrier));
                        }
                    }
                    _ => {}
                }
                if let Some(sieve) = unparse_sieve_core(e) {
                    return format!("sieve {sieve}");
                }
            }
            let mut parts: Vec<String> = args.iter().map(unparse_inline_source).collect();
            for kw in kwargs {
                parts.push(format!("{}={}", kw.key, unparse_expr(&kw.value)));
            }
            format!("{func}({})", parts.join(", "))
        }
        Expr::FieldAccess { obj, field_name } => {
            format!("{}.{field_name}", unparse_expr(obj))
        }
        Expr::Index { obj, index } => format!("{}[{}]", unparse_expr(obj), unparse_expr(index)),
        Expr::ListExpr { items } => {
            let parts: Vec<String> = items.iter().map(unparse_expr).collect();
            format!("[{}]", parts.join(", "))
        }
        Expr::TupleExpr { items } => {
            let parts: Vec<String> = items.iter().map(unparse_expr).collect();
            format!("({})", parts.join(", "))
        }
        Expr::QualifiedIdent { parts, .. } => parts.join("."),
        Expr::If {
            cond,
            then,
            otherwise,
        } => format!(
            "if {} then {} else {}",
            unparse_expr(cond),
            unparse_expr(then),
            unparse_expr(otherwise)
        ),
        Expr::Let { name, value, body } => format!(
            "let {name} = {} in {}",
            unparse_expr(value),
            unparse_expr(body)
        ),
        Expr::Match { scrutinee, cases } => {
            let mut out = format!("match {} with", unparse_expr(scrutinee));
            let case_lines: Vec<String> = cases
                .iter()
                .map(|c| {
                    let guard = c.guard.as_ref().map_or_else(String::new, |condition| {
                        format!(" if {}", unparse_expr(condition))
                    });
                    format!(
                        "{}{guard} -> {}",
                        unparse_match_pattern(&c.pat),
                        unparse_expr(&c.body)
                    )
                })
                .collect();
            out.push_str(&indent_block(case_lines));
            out
        }
        Expr::Do { body } => {
            let mut out = String::from("do");
            let lines: Vec<String> = body.iter().map(unparse_do_stmt).collect();
            out.push_str(&indent_block(lines));
            out
        }
        Expr::Quote { path, transform } => {
            format!("quote {} into {}", path.join("."), unparse_expr(transform))
        }
        Expr::At { inner, range } => {
            format!(
                "{} at {}",
                unparse_expr(inner),
                unparse_zoom_selector(range)
            )
        }
        Expr::Perform { op, args } => {
            let parts: Vec<String> = args.iter().map(unparse_expr).collect();
            format!("perform {op}({})", parts.join(", "))
        }
        Expr::Branch { tag, body } => format!("branch :{tag} {}", unparse_expr(body)),
        Expr::Commit { tag } => format!("commit :{tag}"),
        Expr::Arc { items, curve } => {
            let parts: Vec<String> = items.iter().map(unparse_expr).collect();
            format!("arc [{}] curve :{curve}", parts.join(", "))
        }
        Expr::Automate {
            curve,
            from,
            to,
            span,
            unit,
        } => format!(
            "automate :{curve} from {} to {} over {} {unit}",
            unparse_expr(from),
            unparse_expr(to),
            unparse_expr(span)
        ),
        Expr::LoopForever { body } => format!("loop forever {}", unparse_expr(body)),
        Expr::Cycle { body } => format!("cycle {}", unparse_expr(body)),
        Expr::WeightedChoice { label, items, .. } => {
            let parts: Vec<String> = items.iter().map(unparse_expr).collect();
            let label = label
                .as_ref()
                .map_or_else(String::new, |label| format!(" :{label}"));
            format!("weighted_choice{label} [{}]", parts.join(", "))
        }
        Expr::Seed { label, body } => format!("seed :{label} {}", unparse_expr(body)),
        Expr::RecordExpr { name, fields, .. } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|kw| format!("{}={}", kw.key, unparse_expr(&kw.value)))
                .collect();
            let record = if parts.is_empty() {
                "{}".to_owned()
            } else {
                format!("{{ {} }}", parts.join(", "))
            };
            if name.is_empty() {
                record
            } else {
                format!("{} {record}", name.join("."))
            }
        }
    }
}

fn unparse_markov_symbol(expression: &Expr) -> String {
    match expression {
        Expr::StringLit { value } => format!("\"{value}\""),
        _ => unparse_expr(expression),
    }
}

fn unparse_markov_decl(name: &str, value: &Expr) -> Option<String> {
    let Expr::Call {
        func, args, kwargs, ..
    } = value
    else {
        return None;
    };
    if !kwargs.is_empty() {
        return None;
    }
    match (func.as_str(), args.as_slice()) {
        (
            "markov_estimate",
            [
                order,
                Expr::Symbol { name: axis },
                Expr::Identifier { name: voice, .. },
            ],
        ) => Some(format!(
            "markov {name} order {} over :{axis} from voice {voice}",
            unparse_expr(order)
        )),
        ("markov_inline", [order, Expr::ListExpr { items: states }]) => {
            let mut rendered_states = Vec::with_capacity(states.len());
            for state in states {
                let Expr::TupleExpr { items } = state else {
                    return None;
                };
                let [symbol, Expr::ListExpr { items: transitions }] = items.as_slice() else {
                    return None;
                };
                let mut rendered_transitions = Vec::with_capacity(transitions.len());
                for transition in transitions {
                    let Expr::TupleExpr { items } = transition else {
                        return None;
                    };
                    let [next, weight] = items.as_slice() else {
                        return None;
                    };
                    rendered_transitions.push(format!(
                        "{}: {}",
                        unparse_markov_symbol(next),
                        unparse_expr(weight)
                    ));
                }
                rendered_states.push(format!(
                    "{}: {{ {} }}",
                    unparse_markov_symbol(symbol),
                    rendered_transitions.join(", ")
                ));
            }
            Some(format!(
                "markov {name} order {} {{ {} }}",
                unparse_expr(order),
                rendered_states.join(", ")
            ))
        }
        _ => None,
    }
}

pub(crate) fn unparse_match_pattern(p: &MatchPattern) -> String {
    match p {
        MatchPattern::Record { fields } => format!("{{{}}}", fields.iter().map(|field| {
            if matches!(&field.pat, MatchPattern::Identifier { name } if *name == field.name) {
                field.name.clone()
            } else {
                format!("{} = {}", field.name, unparse_match_pattern(&field.pat))
            }
        }).collect::<Vec<_>>().join(", ")),
        MatchPattern::Tuple { items } => format!(
            "({})",
            items
                .iter()
                .map(unparse_match_pattern)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        MatchPattern::Variant { label, payload } => {
            format!(":{label}({})", unparse_match_pattern(payload))
        }
        MatchPattern::Identifier { name } => name.clone(),
        MatchPattern::Symbol { name } => format!(":{name}"),
        MatchPattern::Integer { value } => value.to_string(),
        MatchPattern::StringLit { value } => format!("'{value}'"),
        MatchPattern::Wildcard => "_".into(),
    }
}

fn unparse_do_stmt(s: &DoStmt) -> String {
    match s {
        DoStmt::Let { name, value } => format!("let {name} = {}", unparse_expr(value)),
        DoStmt::Yield { value } => format!("yield {}", unparse_expr(value)),
        DoStmt::Expr { value } => unparse_expr(value),
    }
}

fn attr_value(v: &AttrValue) -> String {
    match v {
        AttrValue::Integer(i) => i.to_string(),
        AttrValue::Float(f) => format_float(*f),
        AttrValue::String(s) => format!("'{s}'"),
        AttrValue::Bare(s) => s.clone(),
    }
}

fn render_param_name(name: &str) -> String {
    // Bare identifier form if it fits the identifier regex; otherwise
    // emit it as a single-quoted string so the round-trip preserves
    // names containing punctuation, spaces, or digits-at-start.
    let is_ident = !name.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if is_ident {
        name.to_owned()
    } else {
        format!("'{name}'")
    }
}

fn target(t: &BusTarget) -> String {
    match &t.kind {
        PortKind::Device => format!("device '{}'", t.value),
        PortKind::Osc => format!("osc '{}'", t.value),
        PortKind::Cv => format!("cv {}", t.value),
        PortKind::Midi => format!("midi '{}'", t.value),
        PortKind::Synth => {
            if t.value.is_empty() {
                "synth".to_owned()
            } else {
                format!("synth {}", registry_selector(&t.value))
            }
        }
        PortKind::Vst3 => plugin_target("vst3", t),
        PortKind::Clap => plugin_target("clap", t),
        PortKind::Audio => format!("audio '{}'", t.value),
        PortKind::Custom(tag) => format!("{tag} '{}'", t.value),
    }
}

fn registry_selector(value: &str) -> String {
    let is_symbol = !value.is_empty()
        && value
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_alphabetic() || character == '_')
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'));
    if is_symbol {
        format!(":{value}")
    } else {
        format!("'{value}'")
    }
}

fn ergonomic_target(bus_target: &BusTarget, percussion: bool) -> String {
    if percussion {
        format!("kit {}", registry_selector(&bus_target.value))
    } else {
        target(bus_target)
    }
}

fn unparse_role_binding(binding: &RoleVoiceBinding) -> String {
    if binding.role == binding.voice {
        format!("role :{} on {}", binding.role, binding.bus)
    } else {
        format!(
            "role :{} as {} on {}",
            binding.role, binding.voice, binding.bus
        )
    }
}

fn unparse_inline_source(expression: &Expr) -> String {
    if let Expr::Call {
        func, args, kwargs, ..
    } = expression
        && func == "pattern"
    {
        let mut parts = args.iter().map(unparse_expr).collect::<Vec<_>>();
        parts.extend(
            kwargs
                .iter()
                .map(|argument| format!("{}={}", argument.key, unparse_expr(&argument.value))),
        );
        format!("pattern({})", parts.join(", "))
    } else {
        unparse_expr(expression)
    }
}

fn plugin_target(tag: &str, t: &BusTarget) -> String {
    let mut s = format!("{tag} '{}'", t.value);
    if let Some(p) = &t.plugin {
        s.push_str(&format!(" plugin '{p}'"));
    }
    if let Some(p) = &t.preset {
        s.push_str(&format!(" preset '{p}'"));
    }
    s
}

fn attrs_block(entries: &[AttrEntry]) -> String {
    if entries.is_empty() {
        String::new()
    } else {
        let parts: Vec<String> = entries
            .iter()
            .map(|a| format!("{}={}", a.key, attr_value(&a.value)))
            .collect();
        format!(" @ {}", parts.join(", "))
    }
}

fn kwargs_block(kwargs: &[KwArg]) -> String {
    if kwargs.is_empty() {
        String::new()
    } else {
        let parts: Vec<String> = kwargs
            .iter()
            .map(|kw| format!("{}={}", kw.key, unparse_expr(&kw.value)))
            .collect();
        format!(" [{}]", parts.join(", "))
    }
}

fn format_bar_number(v: f64) -> String {
    if v.fract() == 0.0 && v.is_finite() && v.abs() < 1e16 {
        format!("{}", v as i64)
    } else {
        format_float(v)
    }
}

fn format_bpm_number(v: f64) -> String {
    if v.fract() == 0.0 && v.is_finite() && v.abs() < 1e16 {
        format!("{}", v as i64)
    } else {
        format_float(v)
    }
}

fn unparse_tempo_event(at_bar: f64, kind: &TempoKind) -> String {
    match kind {
        TempoKind::Set { bpm } => format!(
            "tempo at bar {} = {}",
            format_bar_number(at_bar),
            format_bpm_number(*bpm),
        ),
        TempoKind::Ramp {
            from_bpm: Some(from),
            target_bpm,
            over_bars,
            curve,
        } if at_bar == 0.0 => {
            // Canonical `@tempo from X to Y over N bars [curve C]`.
            // Curve clause omitted when the curve is the implicit Linear.
            let curve_clause = if matches!(curve, crate::ast::TempoCurve::Linear) {
                String::new()
            } else {
                format!(" curve '{}'", curve.as_token())
            };
            format!(
                "@tempo from {} to {} over {} bars{curve_clause}",
                format_bpm_number(*from),
                format_bpm_number(*target_bpm),
                format_bar_number(*over_bars),
            )
        }
        TempoKind::Ramp {
            from_bpm,
            target_bpm,
            over_bars,
            curve,
        } => {
            // `tempo at bar N ramp to TARGET over BARS bars [curve C]`.
            // `from_bpm`, if present, becomes a sibling `tempo at bar N
            // = FROM` rendered first.
            let curve_clause = if matches!(curve, crate::ast::TempoCurve::Linear) {
                String::new()
            } else {
                format!(" curve '{}'", curve.as_token())
            };
            let ramp = format!(
                "tempo at bar {} ramp to {} over {} bars{curve_clause}",
                format_bar_number(at_bar),
                format_bpm_number(*target_bpm),
                format_bar_number(*over_bars),
            );
            match from_bpm {
                Some(from) => format!(
                    "tempo at bar {} = {}\n{}",
                    format_bar_number(at_bar),
                    format_bpm_number(*from),
                    ramp,
                ),
                None => ramp,
            }
        }
    }
}

/// Canonically render a generic source type.
#[must_use]
pub fn unparse_type_expr(annotation: &crate::ast::TypeExpr) -> String {
    if let Some(row) = annotation.row.as_ref().or(annotation.variant.as_deref()) {
        let is_variant = annotation.variant.is_some();
        let (open, close) = if is_variant { ('<', '>') } else { ('{', '}') };
        let fields = row
            .fields
            .iter()
            .map(|member| {
                if is_variant
                    && member.annotation.path == ["Unit"]
                    && member.annotation.arguments.is_empty()
                {
                    member.name.clone()
                } else {
                    format!("{}: {}", member.name, unparse_type_expr(&member.annotation))
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        return match &row.tail {
            Some(tail) if fields.is_empty() => format!("{open}| {tail}{close}"),
            Some(tail) => format!("{open}{fields} | {tail}{close}"),
            None => format!("{open}{fields}{close}"),
        };
    }
    let head = annotation.path.join(".");
    let mut out = if annotation.arguments.is_empty() {
        head
    } else {
        format!(
            "{head}[{}]",
            annotation
                .arguments
                .iter()
                .map(unparse_type_expr)
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    if let Some(row) = &annotation.effects {
        out.push(' ');
        out.push_str(&unparse_effect_row(&row.instances, row.tail.as_ref()));
    }
    out
}

pub(crate) fn unparse_effect_row(
    instances: &[String],
    tail: Option<&crate::ast::EffectTailAnnotation>,
) -> String {
    let mut row = instances.join(", ");
    if let Some(tail) = tail {
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(&format!("| {}", tail.name));
        if !tail.lacks.is_empty() {
            row.push_str(&format!(" lacks {}", tail.lacks.join(", ")));
        }
    }
    format!("!{{{row}}}")
}

fn unparse_definition_body(value: &Expr) -> String {
    if let Expr::WithInstance {
        name,
        interface,
        body,
        ..
    } = value
    {
        let mut body = body.as_ref();
        let mut lines = Vec::new();
        while let Expr::Let {
            name,
            value,
            body: next,
        } = body
        {
            lines.push(format!("let {name} = {}", unparse_expr(value)));
            body = next;
        }
        if !lines.is_empty() {
            lines.push(unparse_expr(body));
            return format!(
                "with instance {name} : {interface} in{}",
                indent_block(lines)
            );
        }
    }
    unparse_expr(value)
}

/// Unparse a single statement.
pub fn unparse_stmt(s: &Stmt) -> String {
    match s {
        Stmt::Directive { name, value, .. } => format!("{name} {}", unparse_expr(value)),
        Stmt::TempoEvent { at_bar, kind, .. } => unparse_tempo_event(*at_bar, kind),
        Stmt::ClickDecl {
            enabled,
            accent_on,
            volume_db,
            frequency_hz,
            accent_frequency_hz,
            ..
        } => {
            let state = if *enabled { "on" } else { "off" };
            format!(
                "@click {state} accent_on={accent_on} volume={vol} frequency={freq} accent_frequency={af}",
                vol = format_float(f64::from(*volume_db)),
                freq = format_float(f64::from(*frequency_hz)),
                af = format_float(f64::from(*accent_frequency_hz)),
            )
        }
        Stmt::CountInDecl { bars, .. } => format!("@count-in {bars} bars"),
        Stmt::TheoryDecl { axis, value, .. } => format!("theory {axis} : {}", unparse_expr(value)),
        Stmt::BusDecl {
            name, body, attrs, ..
        } => match body {
            BusBody::Target(t) => {
                format!("bus {name}{} : {}", attrs_block(attrs), target(t))
            }
            BusBody::Kit { strokes } => {
                let strokes = strokes
                    .iter()
                    .map(|stroke| format!("{}: {}", stroke.name, registry_selector(&stroke.preset)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("percussion {name} = kit {{ {strokes} }}")
            }
            BusBody::Projection(expr) => {
                format!("bus {name}{} = {}", attrs_block(attrs), unparse_expr(expr))
            }
        },
        Stmt::InstrumentDecl {
            name,
            target,
            percussion,
            ..
        } => {
            let kind = if *percussion {
                "percussion"
            } else {
                "instrument"
            };
            format!("{kind} {name} = {}", ergonomic_target(target, *percussion))
        }
        Stmt::VoiceDecl {
            name, bus, body, ..
        } => {
            format!("voice {name} on {bus} = {}", unparse_expr(body))
        }
        Stmt::InlineVoiceDecl {
            name,
            target,
            percussion,
            body,
            ..
        } => format!(
            "voice {name} with {} = {}",
            ergonomic_target(target, *percussion),
            unparse_expr(body)
        ),
        Stmt::RoleVoicesDecl {
            source,
            scheme,
            bindings,
            ..
        } => format!(
            "voices from {} using roles :{}{}",
            unparse_inline_source(source),
            scheme,
            indent_block(bindings.iter().map(unparse_role_binding))
        ),
        Stmt::LoopDecl { name, voices, .. } => {
            let mut head = format!("loop '{name}'");
            match voices {
                SectionVoices::Unspecified => {}
                SectionVoices::All => head.push_str(" voices all"),
                SectionVoices::Named { names } => {
                    head.push_str(&format!(" voices [{}]", names.join(", ")));
                }
            }
            head
        }
        Stmt::SectionDecl {
            name,
            unit,
            range,
            voices,
            strategy,
            scene,
            intensity,
            theory_override,
            click,
            ..
        } => {
            let mut head = format!("section '{name}'");
            match (unit, range) {
                (SectionUnit::Bars, Some(r)) => {
                    head.push_str(&format!(" bars {}..{}", r.start, r.end));
                }
                (SectionUnit::Cycles, Some(r)) => {
                    head.push_str(&format!(" cycles {}..{}", r.start, r.end));
                }
                (SectionUnit::Gongans, Some(r)) => {
                    head.push_str(&format!(" gongans {}..{}", r.start, r.end));
                }
                (SectionUnit::Free, _) => {
                    head.push_str(" free");
                }
                (_, None) => {}
            }
            match voices {
                SectionVoices::Unspecified => {}
                SectionVoices::All => head.push_str(" voices all"),
                SectionVoices::Named { names } => {
                    head.push_str(&format!(" voices [{}]", names.join(", ")));
                }
            }
            if !strategy.is_empty() {
                head.push_str(&format!(" strategy {strategy}"));
            }
            if !scene.is_empty() {
                head.push_str(&format!(" scene {scene}"));
            }
            if let Some(expr) = intensity {
                head.push_str(&format!(" intensity {}", unparse_expr(expr)));
            }
            if let Some(t) = theory_override {
                head.push_str(&format!(" theory {} : {}", t.axis, unparse_expr(&t.value)));
            }
            if let Some(flag) = click {
                head.push_str(if *flag { " click on" } else { " click off" });
            }
            head
        }
        Stmt::ImprovDecl {
            kind,
            voices,
            options,
            seed,
            state,
            handler,
            ..
        } => {
            let voice_list = voices.join(", ");
            let mut head = format!(
                "improv kernel {kind} on {voice_list}{}",
                kwargs_block(options)
            );
            if let Some(seed_expr) = seed {
                head.push_str(&format!(" seed {}", unparse_expr(seed_expr)));
            }
            if state.is_empty() && handler.is_empty() {
                return head;
            }
            head.push_str(" where");
            let mut body: Vec<String> = state
                .iter()
                .map(|s| format!("state {} = {}", s.name, unparse_expr(&s.value)))
                .collect();
            if !handler.is_empty() {
                let mut h = String::from("handler");
                let clause_lines: Vec<String> = handler
                    .iter()
                    .map(|cl| {
                        format!(
                            "{}({}) -> {}",
                            cl.op,
                            cl.params.join(", "),
                            unparse_expr(&cl.body)
                        )
                    })
                    .collect();
                h.push_str(&indent_block(clause_lines));
                body.push(h);
            }
            head.push_str(&indent_block(body));
            head
        }
        Stmt::TransformDecl { name, body, .. } => match body {
            TransformBody::Short { expr } => format!("transform {name} = {}", unparse_expr(expr)),
            TransformBody::Long {
                source,
                target,
                rules,
                complement,
            } => {
                let mut out = format!("transform {name} : {source} -> {target} where");
                let mut body: Vec<String> = rules
                    .iter()
                    .map(|r| format!("{} \u{21A6} {}", unparse_expr(&r.lhs), unparse_expr(&r.rhs)))
                    .collect();
                if !complement.is_empty() {
                    body.push(format!("complement {}", complement.join(", ")));
                }
                out.push_str(&indent_block(body));
                out
            }
        },
        Stmt::LetDecl { name, value, .. } => unparse_markov_decl(name, value)
            .unwrap_or_else(|| format!("let {name} = {}", unparse_expr(value))),
        Stmt::UseDecl(package_use) => {
            let alias = if package_use.alias.is_empty() {
                String::new()
            } else {
                format!(" as {}", package_use.alias)
            };
            let exposing = if package_use.exposing.is_empty() {
                String::new()
            } else {
                format!(" exposing [{}]", package_use.exposing.join(", "))
            };
            format!("use {}{alias}{exposing}", package_use.package.join("."))
        }
        Stmt::TypeSignatureDecl {
            name,
            annotation,
            effects,
            effect_tail,
            ..
        } => {
            let mut out = format!("{name} : {}", unparse_type_expr(annotation));
            if let Some(row) = effects {
                out.push(' ');
                out.push_str(&unparse_effect_row(row, effect_tail.as_ref()));
            }
            out
        }
        Stmt::EffectDecl {
            instance,
            operation,
            parameters,
            result,
            elaborator,
            ..
        } => format!(
            "effect {instance}.{operation}({}): {}{}",
            parameters
                .iter()
                .map(unparse_type_expr)
                .collect::<Vec<_>>()
                .join(", "),
            unparse_type_expr(result),
            elaborator
                .as_ref()
                .map_or_else(String::new, |name| format!(" using {name}")),
        ),
        Stmt::EffectLawDecl {
            instance,
            name,
            left,
            right,
            ..
        } => format!("effect law {instance}.{name} = {left} == {right}"),
        Stmt::LensLawCheck {
            name,
            wholes,
            parts,
            ..
        } => format!(
            "check lens {name} over [{}, {}]",
            unparse_expr(wholes),
            unparse_expr(parts),
        ),
        Stmt::HandlerLawCheck {
            instance,
            name,
            handler,
            domains,
            ..
        } => format!(
            "check law {instance}.{name} using {handler} over [{}]",
            domains
                .iter()
                .map(unparse_expr)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        Stmt::ValueDecl {
            name,
            params,
            value,
            ..
        } => {
            let params = if params.is_empty() {
                String::new()
            } else {
                format!(
                    "({})",
                    params
                        .iter()
                        .map(|param| match &param.annotation {
                            Some(annotation) => {
                                format!("{}: {}", param.name, unparse_type_expr(annotation))
                            }
                            None => param.name.clone(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            format!("{name}{params} = {}", unparse_definition_body(value))
        }
        Stmt::ImportDecl { source, alias, .. } => {
            if alias.is_empty() {
                format!("import '{source}'")
            } else {
                format!("import '{source}' as {alias}")
            }
        }
        Stmt::ExportDecl { names, .. } => format!("export {}", names.join(", ")),
        Stmt::ModuleSignatureDecl { name, members, .. } => {
            let lines: Vec<String> = members
                .iter()
                .map(|item| format!("{} : {}", item.name, unparse_type_expr(&item.annotation)))
                .collect();
            format!("signature {name} where{}", indent_block(lines))
        }
        Stmt::ModuleApplyDecl {
            name,
            functor,
            arguments,
            ..
        } => {
            format!("module {name} = {functor}({})", arguments.join(", "))
        }
        Stmt::ModuleDecl {
            name,
            params,
            signature,
            extends,
            exports,
            body,
            ..
        } => {
            let mut head = format!("module {name}");
            if !params.is_empty() {
                let parts: Vec<String> = params
                    .iter()
                    .map(|p| {
                        let mut s = p.name.clone();
                        if !p.sort.is_empty() {
                            s.push_str(&format!(" : {}", p.sort));
                        }
                        if let Some(d) = &p.default {
                            s.push_str(&format!(" = {}", unparse_expr(d)));
                        }
                        s
                    })
                    .collect();
                head.push_str(&format!("({})", parts.join(", ")));
            }
            if let Some(signature) = signature {
                head.push_str(&format!(" : {signature}"));
            }
            if !extends.is_empty() {
                head.push_str(&format!(" extends {}", extends.join(", ")));
            }
            if !exports.is_empty() {
                head.push_str(&format!(" exports {}", exports.join(", ")));
            }
            head.push_str(" where");
            let body_lines: Vec<String> = body.iter().map(unparse_stmt).collect();
            head.push_str(&indent_block(body_lines));
            head
        }
        Stmt::CueDecl { name, trigger, .. } => {
            format!("cue '{name}' = {}", unparse_expr(trigger))
        }
        Stmt::OnCueDecl { name, body, .. } => {
            format!("on cue '{name}' : {}", unparse_expr(body))
        }
        Stmt::SolverDecl { name, plan, .. } => {
            let var = match plan.var_order {
                neume_solve::VarOrder::Lex => "lex",
                neume_solve::VarOrder::MinDomain => "min_domain",
                neume_solve::VarOrder::DomWdeg => "dom_wdeg",
                neume_solve::VarOrder::MetricWeightFirst => "metric_weight_first",
                neume_solve::VarOrder::InterlockPairsFirst => "interlock_pairs_first",
            };
            let val = match &plan.val_order {
                neume_solve::ValOrder::Lex => "lex".to_owned(),
                neume_solve::ValOrder::WeightedRandom => "weighted_random".to_owned(),
                neume_solve::ValOrder::NearestTo(anchor) => match anchor {
                    neume_solve::AnchorRef::Pitch(pitch) => format!("nearest({pitch})"),
                    neume_solve::AnchorRef::Voice(voice) => format!("nearest({voice})"),
                    neume_solve::AnchorRef::Variable(variable) => {
                        format!("nearest({variable})")
                    }
                },
                neume_solve::ValOrder::HeuristicScore(rule) => {
                    format!("heuristic_score({})", rule.0)
                }
            };
            let explore = match &plan.explore {
                neume_solve::Explore::Dfs { backjump } => {
                    format!("dfs(backjump: {backjump})")
                }
                other => format!("{other:?}").to_ascii_lowercase(),
            };
            let seed = plan
                .seed
                .map_or_else(String::new, |seed| format!(", seed: {seed}"));
            format!("solver {name} = strategy(var: {var}, val: {val}, explore: {explore}{seed})")
        }
        Stmt::ConstraintDecl {
            name, params, body, ..
        } => {
            format!(
                "constraint {name}({}) = {}",
                params.join(", "),
                unparse_expr(body)
            )
        }
        Stmt::ZoomBlock { selector, body, .. } => {
            let mut out = format!("zoom {} where", unparse_zoom_selector(selector));
            let lines: Vec<String> = body.iter().map(unparse_stmt).collect();
            out.push_str(&indent_block(lines));
            out
        }
        Stmt::HookDecl { event, body, .. } => {
            let mut out = event.clone();
            let lines: Vec<String> = body.iter().map(unparse_stmt).collect();
            out.push_str(&indent_block(lines));
            out
        }
        Stmt::AlbumDecl { name, value, .. } => {
            format!("album {name} = {}", unparse_expr(value))
        }
        Stmt::MacroDecl {
            name,
            range,
            params,
            body,
            ..
        } => {
            let mut head = format!("macro {name}");
            if let Some(r) = range {
                head.push_str(&format!(" {}..{}", r.lo, r.hi));
            }
            if !params.is_empty() {
                let parts: Vec<String> = params.iter().map(unparse_macro_param).collect();
                head.push_str(&format!("({})", parts.join(", ")));
            }
            match body {
                MacroBody::Expr { body } => {
                    head.push_str(&format!(" = {}", unparse_expr(body)));
                    head
                }
                MacroBody::Controls { rows } => {
                    head.push_str(" controls");
                    head.push_str(&indent_block(rows.iter().map(unparse_macro_control)));
                    head
                }
            }
        }
        Stmt::ModDecl { name, source, .. } => {
            format!("mod {name} = {}", unparse_mod_source(source))
        }
        Stmt::SendDecl { name, chain, .. } => {
            format!("send {name} : {}", unparse_effect_chain(chain))
        }
        Stmt::FxDecl { track, chain, .. } => {
            format!("fx {track} : {}", unparse_effect_chain(chain))
        }
        Stmt::SceneDecl { name, body, .. } => {
            let actions: Vec<String> = body.iter().map(unparse_scene_action).collect();
            format!("scene '{name}' = {}", actions.join(", "))
        }
        Stmt::DeviceDecl {
            name,
            profile,
            attrs,
            ..
        } => {
            let attr_parts: Vec<String> = attrs
                .iter()
                .map(|a| format!("{}={}", a.key, attr_value(&a.value)))
                .collect();
            format!(
                "device {name} = {} {{ {} }}",
                profile.join("."),
                attr_parts.join(", ")
            )
        }
        Stmt::SurfaceDecl { name, body, .. } => {
            let mut out = format!("surface {name}");
            let lines: Vec<String> = body.iter().map(unparse_surface_clause).collect();
            out.push_str(&indent_block(lines));
            out
        }
        Stmt::MappingDecl {
            surface,
            is_bind,
            rules,
            ..
        } => {
            let op = if *is_bind { ":=" } else { "=" };
            let mut out = format!("mapping {surface} {op}");
            let lines: Vec<String> = rules.iter().map(unparse_mapping_rule).collect();
            out.push_str(&indent_block(lines));
            out
        }
        Stmt::ParamMapping {
            host, param, expr, ..
        } => {
            format!(
                "param {host}.{} = {}",
                render_param_name(param),
                unparse_expr(expr)
            )
        }
        Stmt::GroupDecl {
            name,
            submix,
            members,
            volume_db,
            pan,
            mute,
            solo,
            ..
        } => {
            let mut out = format!("group {name}");
            if *submix {
                out.push_str(" submix");
            }
            out.push_str(" { ");
            out.push_str(&members.join(" "));
            out.push_str(" }");
            if let Some(v) = volume_db {
                out.push_str(&format!(" volume {}", format_signed(*v)));
            }
            if let Some(p) = pan {
                out.push_str(&format!(" pan {}", format_signed(*p)));
            }
            if *mute {
                out.push_str(" mute");
            }
            if *solo {
                out.push_str(" solo");
            }
            out
        }
        Stmt::SendRoute {
            source,
            return_name,
            amount_db,
            mode,
            ..
        } => {
            let mut out = format!("send {source} -> {return_name}");
            if amount_db.abs() > f32::EPSILON {
                out.push_str(&format!(" amount={}", format_signed(*amount_db)));
            }
            if matches!(mode, SendRouteMode::Pre) {
                out.push_str(" mode=pre");
            }
            out
        }
        Stmt::InputDecl {
            name,
            port,
            channel,
            ..
        } => {
            let mut out = format!("input {name} : midi '{port}'");
            if let Some(ch) = channel {
                out.push_str(&format!(" channel {ch}"));
            }
            out
        }
        Stmt::PerformanceMacroDecl {
            name, step, states, ..
        } => {
            let mut out = format!("macro {name} using {step}");
            if let Some(states) = states {
                out.push_str(&format!(" over {}", unparse_expr(states)));
            }
            out
        }
        Stmt::PerformanceRouteDecl {
            source,
            name,
            controls,
            outputs,
            ..
        } => {
            let lines = controls
                .iter()
                .map(unparse_performance_control)
                .chain(outputs.iter().map(|output| {
                    format!(
                        "{} -> {}",
                        output.lane,
                        unparse_route_target(&output.target)
                    )
                }))
                .collect::<Vec<_>>();
            format!(
                "route {source} -> macro {name} where{}",
                indent_block(lines)
            )
        }
        Stmt::RouteDecl {
            source,
            filter,
            target,
            mapping,
            ..
        } => {
            let mut out = format!("route {source}");
            out.push_str(&unparse_route_filter(filter));
            out.push_str(" -> ");
            out.push_str(&unparse_route_target(target));
            if let Some(mapping) = mapping {
                out.push_str(&format!(" using {mapping}"));
            }
            out
        }
        Stmt::RecordDecl { name, fields, .. } => {
            let mut out = format!("record {name} where");
            let lines: Vec<String> = fields
                .iter()
                .map(|f| format!("{} : {}", f.name, unparse_sort_expr(&f.sort)))
                .collect();
            out.push_str(&indent_block(lines));
            out
        }
        Stmt::MidiClockDecl { body, .. } => unparse_midi_clock(body),
    }
}

/// Display a performance binding in its source form.
#[must_use]
pub fn unparse_performance_control(control: &crate::ast::PerformanceControl) -> String {
    let input = if let Some(cv) = control.cv {
        format!("cv {} from {} to {}", cv.channel, cv.low, cv.high)
    } else {
        unparse_route_filter(&control.filter)
            .trim_start()
            .to_owned()
    };
    let timing = if control.downbeat == Some(true) {
        " on downbeat"
    } else {
        ""
    };
    format!("{input} -> :{}{timing}", control.gesture)
}

pub(crate) fn unparse_route_filter(filter: &RouteFilter) -> String {
    let mut out = String::new();
    match filter {
        RouteFilter::Any => {}
        RouteFilter::Note { range, channel } => {
            out.push_str(" note");
            if let Some((lo, hi)) = range {
                if lo == hi {
                    out.push_str(&format!(" {lo}"));
                } else {
                    out.push_str(&format!(" {lo}..{hi}"));
                }
            }
            if let Some(ch) = channel {
                out.push_str(&format!(" channel {ch}"));
            }
        }
        RouteFilter::Cc { number, channel } => {
            out.push_str(&format!(" cc {number}"));
            if let Some(ch) = channel {
                out.push_str(&format!(" channel {ch}"));
            }
        }
    }
    out
}

pub(crate) fn unparse_route_target(target: &RouteTarget) -> String {
    let mut out = String::new();
    match target {
        RouteTarget::Bus { name } => out.push_str(name),
        RouteTarget::Param { host, name } => {
            out.push_str(&format!("{host}.{}", render_param_name(name)));
        }
        RouteTarget::Command { name } => out.push_str(&format!("command '{name}'")),
        RouteTarget::Scene { index } => out.push_str(&format!("scene {index}")),
        RouteTarget::SceneBank { scenes } => {
            let names = scenes
                .iter()
                .map(|name| format!("'{name}'"))
                .collect::<Vec<_>>();
            out.push_str(&format!("scene [{}]", names.join(", ")));
        }
        RouteTarget::LaunchClip { track, scene } => {
            out.push_str(&format!("launch track '{track}' scene {scene}"));
        }
    }
    out
}

fn unparse_midi_clock(body: &MidiClockBody) -> String {
    match body {
        MidiClockBody::Role { role, port } => {
            let role_text = match role {
                MidiClockRole::Master => "master",
                MidiClockRole::Slave => "slave",
            };
            format!("@midi-clock {role_text} on '{port}'")
        }
        MidiClockBody::SendTransport { enabled } => {
            let v = if *enabled { "on" } else { "off" };
            format!("@midi-clock send-transport {v}")
        }
        MidiClockBody::PllBandwidth { value } => {
            format!("@midi-clock pll-bandwidth {}", render_number(*value))
        }
        MidiClockBody::OffsetMs { value } => {
            format!("@midi-clock offset-ms {}", render_number(*value))
        }
    }
}

fn render_number(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

/// Render a sort expression back to canonical source.
pub fn unparse_sort_expr(s: &SortExpr) -> String {
    match s {
        SortExpr::Identifier { name } => name.clone(),
        SortExpr::Qualified { parts } => parts.join("."),
        SortExpr::Index { base, params } => {
            let parts: Vec<String> = params.iter().map(unparse_sort_expr).collect();
            format!("{}[{}]", base.join("."), parts.join(", "))
        }
    }
}

fn unparse_macro_param(p: &MacroParam) -> String {
    let mut out = p.name.clone();
    if let Some(s) = &p.sort {
        out.push_str(&format!(": {s}"));
    }
    if let Some(d) = &p.default {
        out.push_str(&format!(" = {}", unparse_expr(d)));
    }
    out
}

fn unparse_macro_control(c: &MacroControl) -> String {
    let mut out = format!(
        "{} {}..{}",
        c.target.join("."),
        unparse_expr(&c.range_low),
        unparse_expr(&c.range_high)
    );
    if let Some(u) = &c.unit {
        out.push_str(&format!(" {u}"));
    }
    out
}

fn unparse_mod_source(s: &ModSource) -> String {
    fn join_kwargs(kwargs: &[KwArg]) -> String {
        kwargs
            .iter()
            .map(|k| format!("{}={}", k.key, unparse_expr(&k.value)))
            .collect::<Vec<_>>()
            .join(" ")
    }
    match s {
        ModSource::Lfo { kwargs } => format!("lfo {}", join_kwargs(kwargs)),
        ModSource::Env { kwargs, trigger } => {
            let mut out = format!("env {}", join_kwargs(kwargs));
            if let Some(t) = trigger {
                out.push_str(&format!(" trigger {}", unparse_expr(t)));
            }
            out
        }
        ModSource::Follow { source, kwargs } => {
            let mut out = format!("env.follow {}", unparse_expr(source));
            if !kwargs.is_empty() {
                out.push(' ');
                out.push_str(&join_kwargs(kwargs));
            }
            out
        }
        ModSource::Cc { number } => format!("cc {number}"),
        ModSource::Expr { body } => unparse_expr(body),
    }
}

fn unparse_effect_chain(e: &EffectChain) -> String {
    let mut out = e.kind.clone();
    for kw in &e.kwargs {
        out.push_str(&format!(" {}={}", kw.key, unparse_expr(&kw.value)));
    }
    out
}

fn unparse_scene_action(a: &SceneAction) -> String {
    match a {
        SceneAction::Mute { voices } => format!("mute [{}]", voices.join(", ")),
        SceneAction::Unmute { voices } => match voices {
            Some(vs) => format!("unmute [{}]", vs.join(", ")),
            None => "unmute all".into(),
        },
        SceneAction::Set { target, value } => {
            format!("{} = {}", target.join("."), unparse_expr(value))
        }
    }
}

fn unparse_surface_clause(c: &SurfaceClause) -> String {
    match c {
        SurfaceClause::Layout { body } => format!("layout {}", unparse_expr(body)),
        SurfaceClause::ControlProtocol { protocol } => {
            format!("control_protocol '{protocol}'")
        }
        SurfaceClause::Caps { body } => format!("caps {}", unparse_expr(body)),
    }
}

fn unparse_mapping_rule(r: &MappingRule) -> String {
    match r {
        MappingRule::Binding {
            sensor,
            target,
            modifiers,
        } => {
            let mut out = format!("{} -> {}", unparse_sensor_pat(sensor), unparse_expr(target));
            if !modifiers.is_empty() {
                let parts: Vec<String> = modifiers.iter().map(unparse_binding_modifier).collect();
                out.push_str(&format!(" ({})", parts.join(", ")));
            }
            out
        }
        MappingRule::Event {
            event,
            sensor,
            duration_ms,
            action,
        } => {
            let kw = match event {
                EventKind::Press => "press",
                EventKind::Release => "release",
                EventKind::Hold => "hold",
            };
            let mut out = format!("on {kw} {}", unparse_sensor_pat(sensor));
            if let Some(d) = duration_ms {
                out.push_str(&format!(" {} ms", unparse_expr(d)));
            }
            out.push_str(&format!(" : {}", unparse_expr(action)));
            out
        }
    }
}

fn unparse_sensor_pat(s: &SensorPat) -> String {
    let mut out = s.kind.clone();
    if let Some(idx) = &s.index {
        out.push_str(&unparse_sensor_index(idx));
    }
    out
}

fn unparse_sensor_index(s: &SensorIndex) -> String {
    match s {
        SensorIndex::Integer { value } => format!(" {value}"),
        SensorIndex::Pair { row, col } => format!(" {row}, {col}"),
        SensorIndex::List { values } => {
            let parts: Vec<String> = values.iter().map(i64::to_string).collect();
            format!(" [{}]", parts.join(", "))
        }
        SensorIndex::Range { range } => format!(" {}..{}", range.start, range.end),
        SensorIndex::RangePair { rows, cols } => format!(
            " {}..{}, {}..{}",
            rows.start, rows.end, cols.start, cols.end
        ),
        SensorIndex::Symbol { name } => format!(" :{name}"),
    }
}

fn unparse_binding_modifier(m: &BindingModifier) -> String {
    let mut out = m.key.clone();
    if let Some(v) = &m.value {
        out.push_str(&format!("={}", unparse_expr(v)));
    }
    out
}

/// Render a zoom selector to its canonical source spelling.
///
/// This is crate-visible because Panproto lowering records the same spelling
/// for the structural `at` range argument.
pub(crate) fn unparse_zoom_selector(s: &ZoomSelector) -> String {
    match s {
        ZoomSelector::Section { name } => format!("section '{name}'"),
        ZoomSelector::Voice { name, inner } => {
            let mut out = format!("voice {name}");
            if let Some(inner) = inner {
                out.push_str(&format!(" at {}", unparse_zoom_selector(inner)));
            }
            out
        }
        ZoomSelector::Phrase { name } => format!("phrase '{name}'"),
        ZoomSelector::Tick { range } => format!("tick {}..{}", range.start, range.end),
        ZoomSelector::Cycle { range } => format!("cycle {}..{}", range.start, range.end),
    }
}

/// Unparse a whole program. The output ends with a single trailing newline.
pub fn unparse(prog: &Program) -> String {
    let mut out = String::new();
    for s in &prog.statements {
        out.push_str(&unparse_stmt(s));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{BarRange, BusTarget, Span};

    #[test]
    fn directive_unparses_with_leading_at_name() {
        let s = Stmt::Directive {
            span: Span::default(),
            name: "@bpm".into(),
            value: Expr::Number {
                value: 128.0,
                is_float: false,
                unit: String::new(),
            },
        };
        assert_eq!(unparse_stmt(&s), "@bpm 128");
    }

    #[test]
    fn midi_clock_master_unparses() {
        let s = Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::Role {
                role: MidiClockRole::Master,
                port: "IAC Driver Bus 1".into(),
            },
        };
        assert_eq!(unparse_stmt(&s), "@midi-clock master on 'IAC Driver Bus 1'");
    }

    #[test]
    fn midi_clock_slave_unparses() {
        let s = Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::Role {
                role: MidiClockRole::Slave,
                port: "Octatrack MIDI".into(),
            },
        };
        assert_eq!(unparse_stmt(&s), "@midi-clock slave on 'Octatrack MIDI'");
    }

    #[test]
    fn midi_clock_send_transport_unparses() {
        let s = Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::SendTransport { enabled: true },
        };
        assert_eq!(unparse_stmt(&s), "@midi-clock send-transport on");
        let s = Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::SendTransport { enabled: false },
        };
        assert_eq!(unparse_stmt(&s), "@midi-clock send-transport off");
    }

    #[test]
    fn midi_clock_settings_unparse() {
        let s = Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::PllBandwidth { value: 0.1 },
        };
        assert_eq!(unparse_stmt(&s), "@midi-clock pll-bandwidth 0.1");
        let s = Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::OffsetMs { value: 3.5 },
        };
        assert_eq!(unparse_stmt(&s), "@midi-clock offset-ms 3.5");
    }

    #[test]
    fn midi_clock_unparse_round_trips_through_parse() {
        let srcs = [
            "@midi-clock master on 'IAC Driver Bus 1'\n",
            "@midi-clock slave on 'Octatrack MIDI'\n",
            "@midi-clock send-transport off\n",
            "@midi-clock pll-bandwidth 0.1\n",
            "@midi-clock offset-ms 3.5\n",
        ];
        for src in srcs {
            let prog = crate::parse(src).expect("parse");
            let rendered = unparse(&prog);
            let prog2 = crate::parse(&rendered).expect("re-parse");
            assert_eq!(prog, prog2, "round-trip mismatch for {src:?}");
        }
    }

    #[test]
    fn voice_decl_unparses_with_pipe_body() {
        let s = Stmt::VoiceDecl {
            span: Span::default(),
            name: "kick".into(),
            bus: "drums".into(),
            body: Expr::Pipe {
                span: Span::default(),
                left: Box::new(Expr::MiniString {
                    source: "bd ~".into(),
                }),
                right: Box::new(Expr::Identifier {
                    span: Span::default(),
                    name: "humanize".into(),
                }),
            },
        };
        assert_eq!(
            unparse_stmt(&s),
            "voice kick on drums = \"bd ~\" |> humanize"
        );
    }

    #[test]
    fn macro_controls_round_trip_with_canonical_indentation() {
        let source = "\
macro brightness 0..1 controls
    pad.cutoff 0.1..0.9
    pad.resonance 0.0..0.5
";
        let first = crate::parse(source).expect("macro controls fixture parses");
        let formatted = unparse(&first);
        assert_eq!(formatted, source);

        let reparsed = crate::parse(&formatted).expect("formatted macro controls reparse");
        assert_eq!(
            unparse(&reparsed),
            formatted,
            "macro controls formatting must be idempotent"
        );
        let Stmt::MacroDecl {
            body: MacroBody::Controls { rows },
            ..
        } = &reparsed.statements[0]
        else {
            panic!("formatted fixture must remain a controls macro");
        };
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn section_with_voices_and_strategy_round_trips_format() {
        let s = Stmt::SectionDecl {
            span: Span::default(),
            name: "A".into(),
            unit: SectionUnit::Bars,
            range: Some(BarRange { start: 0, end: 16 }),
            voices: SectionVoices::Named {
                names: vec!["kick".into(), "snare".into()],
            },
            strategy: "basic".into(),
            scene: String::new(),
            intensity: None,
            theory_override: None,
            click: None,
        };
        assert_eq!(
            unparse_stmt(&s),
            "section 'A' bars 0..16 voices [kick, snare] strategy basic"
        );
    }

    #[test]
    fn bus_decl_with_attrs_and_device_target() {
        let s = Stmt::BusDecl {
            span: Span::default(),
            name: "drums".into(),
            body: BusBody::Target(BusTarget {
                kind: PortKind::Device,
                value: "Elektron/Digitakt".into(),
                plugin: None,
                preset: None,
            }),
            attrs: vec![AttrEntry {
                key: "ch".into(),
                value: AttrValue::Integer(10),
            }],
        };
        assert_eq!(
            unparse_stmt(&s),
            "bus drums @ ch=10 : device 'Elektron/Digitakt'"
        );
    }

    #[test]
    fn bus_decl_with_synth_target_named_preset() {
        let s = Stmt::BusDecl {
            span: Span::default(),
            name: "piano".into(),
            body: BusBody::Target(BusTarget {
                kind: PortKind::Synth,
                value: "epiano".into(),
                plugin: None,
                preset: None,
            }),
            attrs: vec![],
        };
        assert_eq!(unparse_stmt(&s), "bus piano : synth :epiano");
    }

    #[test]
    fn bus_decl_with_synth_target_default_preset() {
        let s = Stmt::BusDecl {
            span: Span::default(),
            name: "lead".into(),
            body: BusBody::Target(BusTarget {
                kind: PortKind::Synth,
                value: String::new(),
                plugin: None,
                preset: None,
            }),
            attrs: vec![],
        };
        assert_eq!(unparse_stmt(&s), "bus lead : synth");
    }

    #[test]
    fn bus_decl_with_vst3_plugin_and_preset() {
        let s = Stmt::BusDecl {
            span: Span::default(),
            name: "prophet".into(),
            body: BusBody::Target(BusTarget {
                kind: PortKind::Vst3,
                value: "/Library/Audio/Plug-Ins/VST3/Prophet-5 V.vst3".into(),
                plugin: Some("Prophet-5 V".into()),
                preset: Some("/tmp/x.vstpreset".into()),
            }),
            attrs: vec![],
        };
        assert_eq!(
            unparse_stmt(&s),
            "bus prophet : vst3 '/Library/Audio/Plug-Ins/VST3/Prophet-5 V.vst3' \
             plugin 'Prophet-5 V' preset '/tmp/x.vstpreset'"
        );
    }

    #[test]
    fn bus_decl_with_clap_preset_only() {
        let s = Stmt::BusDecl {
            span: Span::default(),
            name: "c".into(),
            body: BusBody::Target(BusTarget {
                kind: PortKind::Clap,
                value: "c.clap".into(),
                plugin: None,
                preset: Some("patches/a.clap-preset".into()),
            }),
            attrs: vec![],
        };
        assert_eq!(
            unparse_stmt(&s),
            "bus c : clap 'c.clap' preset 'patches/a.clap-preset'"
        );
    }

    #[test]
    fn unparse_emits_trailing_newline() {
        let p = Program {
            statements: vec![Stmt::ExportDecl {
                span: Span::default(),
                names: vec!["a".into(), "b".into()],
            }],
        };
        assert_eq!(unparse(&p), "export a, b\n");
    }

    // ===== Augmented coverage: forms not exercised above. =====

    #[test]
    fn automate_expr_unparses() {
        let e = Expr::Automate {
            curve: "exp".into(),
            from: Box::new(Expr::Identifier {
                span: Span::default(),
                name: "a".into(),
            }),
            to: Box::new(Expr::Identifier {
                span: Span::default(),
                name: "b".into(),
            }),
            span: Box::new(Expr::Identifier {
                span: Span::default(),
                name: "s".into(),
            }),
            unit: "bars".into(),
        };
        assert_eq!(unparse_expr(&e), "automate :exp from a to b over s bars");
    }

    #[test]
    fn mod_decl_lfo_unparses() {
        let s = Stmt::ModDecl {
            span: Span::default(),
            name: "wob".into(),
            source: ModSource::Lfo {
                kwargs: vec![KwArg {
                    key: "rate".into(),
                    value: Expr::Identifier {
                        span: Span::default(),
                        name: "two".into(),
                    },
                }],
            },
        };
        assert_eq!(unparse_stmt(&s), "mod wob = lfo rate=two");
    }

    #[test]
    fn mod_decl_env_with_trigger_unparses() {
        let s = Stmt::ModDecl {
            span: Span::default(),
            name: "e".into(),
            source: ModSource::Env {
                kwargs: vec![KwArg {
                    key: "attack".into(),
                    value: Expr::Identifier {
                        span: Span::default(),
                        name: "ten".into(),
                    },
                }],
                trigger: Some(Expr::Identifier {
                    span: Span::default(),
                    name: "gate".into(),
                }),
            },
        };
        let out = unparse_stmt(&s);
        assert!(out.contains("env"));
        assert!(out.contains("attack=ten"));
        assert!(out.contains("trigger gate"));
    }

    #[test]
    fn weighted_choice_unparses() {
        let e = Expr::WeightedChoice {
            span: Span::default(),
            label: None,
            items: vec![
                Expr::Identifier {
                    span: Span::default(),
                    name: "a".into(),
                },
                Expr::Identifier {
                    span: Span::default(),
                    name: "b".into(),
                },
            ],
        };
        assert_eq!(unparse_expr(&e), "weighted_choice [a, b]");
    }

    #[test]
    fn distribution_surface_unparses_and_round_trips() {
        let source = concat!(
            "let a = dist { 60: 3, 62: 1 }\n",
            "let b = mix [(2, a), (1, dist { 67: 1 })]\n",
            "let c = condition b by :in_field\n",
            "let d = temper c by 0.5\n",
            "let note = draw d\n",
        );
        let first = crate::parse(source).unwrap();
        let rendered = unparse(&first);
        assert_eq!(crate::parse(&rendered).unwrap(), first);
        assert!(rendered.contains("dist { 60: 3, 62: 1 }"));
        assert!(rendered.contains("condition b by :in_field"));
        assert!(rendered.contains("draw d"));
    }

    #[test]
    fn do_with_yield_let_expr_unparses() {
        let e = Expr::Do {
            body: vec![
                DoStmt::Let {
                    name: "x".into(),
                    value: Expr::Identifier {
                        span: Span::default(),
                        name: "v".into(),
                    },
                },
                DoStmt::Yield {
                    value: Expr::Identifier {
                        span: Span::default(),
                        name: "x".into(),
                    },
                },
                DoStmt::Expr {
                    value: Expr::Identifier {
                        span: Span::default(),
                        name: "side".into(),
                    },
                },
            ],
        };
        let s = unparse_expr(&e);
        assert!(s.starts_with("do\n"));
        assert!(s.contains("    let x = v"));
        assert!(s.contains("    yield x"));
        assert!(s.contains("    side"));
    }

    #[test]
    fn perform_branch_commit_unparse() {
        let perform = Expr::Perform {
            op: "op".into(),
            args: vec![
                Expr::Identifier {
                    span: Span::default(),
                    name: "a".into(),
                },
                Expr::Identifier {
                    span: Span::default(),
                    name: "b".into(),
                },
            ],
        };
        assert_eq!(unparse_expr(&perform), "perform op(a, b)");
        let branch = Expr::Branch {
            tag: "left".into(),
            body: Box::new(Expr::Identifier {
                span: Span::default(),
                name: "x".into(),
            }),
        };
        assert_eq!(unparse_expr(&branch), "branch :left x");
        let commit = Expr::Commit {
            tag: "right".into(),
        };
        assert_eq!(unparse_expr(&commit), "commit :right");
    }

    #[test]
    fn long_form_transform_unparses() {
        let s = Stmt::TransformDecl {
            span: Span::default(),
            name: "l".into(),
            body: TransformBody::Long {
                source: "S".into(),
                target: "T".into(),
                rules: vec![crate::ast::TransformRule {
                    lhs: Expr::Identifier {
                        span: Span::default(),
                        name: "a".into(),
                    },
                    rhs: Expr::Identifier {
                        span: Span::default(),
                        name: "b".into(),
                    },
                }],
                complement: vec!["c".into()],
            },
        };
        let out = unparse_stmt(&s);
        assert!(out.starts_with("transform l : S -> T where"));
        assert!(out.contains("    a \u{21A6} b"));
        assert!(out.contains("    complement c"));
    }

    #[test]
    fn group_decl_unparses_and_round_trips_through_parser() {
        let s = Stmt::GroupDecl {
            span: Span::default(),
            name: "drums".into(),
            submix: true,
            members: vec!["kick".into(), "snare".into()],
            volume_db: Some(-3.0),
            pan: Some(0.5),
            mute: false,
            solo: true,
        };
        let line = unparse_stmt(&s);
        assert_eq!(
            line,
            "group drums submix { kick snare } volume -3 pan 0.5 solo"
        );
        // And the line parses back into the same Stmt.
        let prog = crate::parse(&format!("{line}\n")).expect("parse");
        assert_eq!(prog.statements.len(), 1);
        assert_eq!(prog.statements[0], s);
    }

    #[test]
    fn send_route_unparses_and_round_trips() {
        let s = Stmt::SendRoute {
            span: Span::default(),
            source: "drums".into(),
            return_name: "room".into(),
            amount_db: -12.0,
            mode: crate::ast::SendRouteMode::Pre,
        };
        let line = unparse_stmt(&s);
        assert_eq!(line, "send drums -> room amount=-12 mode=pre");
        let prog = crate::parse(&format!("{line}\n")).expect("parse");
        assert_eq!(prog.statements[0], s);
    }

    #[test]
    fn click_decl_round_trips_through_parse_unparse() {
        let src = "@click on accent_on=1 volume=-12.0 frequency=1000.0 accent_frequency=1500.0\n";
        let prog = crate::walk::parse(src).expect("parse");
        let out = unparse(&prog);
        let prog2 = crate::walk::parse(&out).expect("re-parse");
        assert_eq!(prog, prog2);
    }

    #[test]
    fn count_in_decl_round_trips_through_parse_unparse() {
        let src = "@count-in 2 bars\n";
        let prog = crate::walk::parse(src).expect("parse");
        let out = unparse(&prog);
        assert_eq!(out.trim(), "@count-in 2 bars");
        let prog2 = crate::walk::parse(&out).expect("re-parse");
        assert_eq!(prog, prog2);
    }

    #[test]
    fn section_decl_click_clause_round_trips() {
        let src_on = "section 'verse' bars 0..8 voices all click on\n";
        let prog = crate::walk::parse(src_on).expect("parse");
        let out = unparse(&prog);
        assert!(out.trim_end().ends_with("click on"));
        let prog2 = crate::walk::parse(&out).expect("re-parse");
        assert_eq!(prog, prog2);

        let src_off = "section 'silent' bars 8..12 voices all click off\n";
        let prog = crate::walk::parse(src_off).expect("parse");
        let out = unparse(&prog);
        assert!(out.trim_end().ends_with("click off"));
        let prog2 = crate::walk::parse(&out).expect("re-parse");
        assert_eq!(prog, prog2);
    }

    #[test]
    fn input_decl_unparses_with_and_without_channel() {
        let s = Stmt::InputDecl {
            span: Span::default(),
            name: "keys".into(),
            port: "IAC".into(),
            channel: Some(1),
        };
        assert_eq!(unparse_stmt(&s), "input keys : midi 'IAC' channel 1");
        let s = Stmt::InputDecl {
            span: Span::default(),
            name: "pads".into(),
            port: "Push".into(),
            channel: None,
        };
        assert_eq!(unparse_stmt(&s), "input pads : midi 'Push'");
    }

    #[test]
    fn route_decl_unparses_all_target_shapes() {
        use crate::ast::{RouteFilter, RouteTarget};
        let bus = Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "keys".into(),
            filter: RouteFilter::Any,
            target: RouteTarget::Bus {
                name: "lead".into(),
            },
        };
        assert_eq!(unparse_stmt(&bus), "route keys -> lead");
        let cc = Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "keys".into(),
            filter: RouteFilter::Cc {
                number: 1,
                channel: None,
            },
            target: RouteTarget::Param {
                host: "lead".into(),
                name: "Filter Frequency".into(),
            },
        };
        assert_eq!(
            unparse_stmt(&cc),
            "route keys cc 1 -> lead.'Filter Frequency'"
        );
        let cmd = Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "pads".into(),
            filter: RouteFilter::Cc {
                number: 113,
                channel: None,
            },
            target: RouteTarget::Command {
                name: "play".into(),
            },
        };
        assert_eq!(unparse_stmt(&cmd), "route pads cc 113 -> command 'play'");
        let scene = Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "pads".into(),
            filter: RouteFilter::Note {
                range: Some((36, 36)),
                channel: Some(16),
            },
            target: RouteTarget::Scene { index: 0 },
        };
        assert_eq!(
            unparse_stmt(&scene),
            "route pads note 36 channel 16 -> scene 0"
        );
        let launch = Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "pads".into(),
            filter: RouteFilter::Note {
                range: Some((36, 48)),
                channel: None,
            },
            target: RouteTarget::LaunchClip {
                track: "kick".into(),
                scene: 0,
            },
        };
        assert_eq!(
            unparse_stmt(&launch),
            "route pads note 36..48 -> launch track 'kick' scene 0"
        );
    }

    #[test]
    fn input_and_route_parse_unparse_round_trip() {
        let src = concat!(
            "input keys : midi 'IAC' channel 1\n",
            "input pads : midi 'Push'\n",
            "route keys -> lead\n",
            "route keys cc 1 -> lead.'Filter Frequency'\n",
            "route pads cc 113 -> command 'play'\n",
            "route pads note 36 channel 16 -> scene 0\n",
            "route pads note 36..48 -> launch track 'kick' scene 0\n",
        );
        let prog = crate::parse(src).expect("parse");
        let out = unparse(&prog);
        let prog2 = crate::parse(&out).expect("re-parse");
        assert_eq!(prog, prog2, "round-trip mismatch:\n{out}");
    }

    #[test]
    fn route_source_accepts_a_device_name() {
        // A `device` declaration's name is a valid `route` source on
        // the AST / parser side. `from_program` resolves it through
        // the device profile's `midi` attribute; the grammar itself
        // doesn't distinguish input names from device names because
        // both flow through the same identifier slot.
        let src = concat!(
            "device octatrack = elektron.octatrack { midi='IAC Driver Bus 1' }\n",
            "route octatrack -> lead\n",
        );
        let prog = crate::parse(src).expect("parse");
        let out = unparse(&prog);
        let prog2 = crate::parse(&out).expect("re-parse");
        assert_eq!(prog, prog2);
    }

    #[test]
    fn loop_forever_and_cycle_unparse() {
        assert_eq!(
            unparse_expr(&Expr::LoopForever {
                body: Box::new(Expr::Identifier {
                    span: Span::default(),
                    name: "step".into()
                }),
            }),
            "loop forever step"
        );
        assert_eq!(
            unparse_expr(&Expr::Cycle {
                body: Box::new(Expr::Identifier {
                    span: Span::default(),
                    name: "ostinato".into(),
                }),
            }),
            "cycle ostinato"
        );
    }
}
