//! Argument help for score operations with callable signatures.

use neume_app::completion::CompletionRecord;
use neume_dsl::syntax_completion::{ArgumentPart, CallSite, CallStyle};
use neume_dsl::{Expr, Program, Stmt, TypeExpr};

use crate::{CompletionKind, Suggestion};

#[derive(Clone, Copy)]
enum Kind {
    Any,
    Int,
    Nonnegative,
    Positive,
    Number,
    Probability,
    Pitch,
    Stroke,
    Bool,
    Text,
    Symbol,
    Frame,
    Tuning,
    Transform,
    Pattern,
    Bar,
    Choices(&'static [&'static str]),
    List(&'static Kind),
    Tuple(&'static [Kind]),
}

use Kind::{
    Any, Bar, Bool, Choices, Frame, Int, List, Nonnegative, Number, Pattern, Pitch, Positive,
    Probability, Stroke, Symbol, Text, Transform, Tuning, Tuple,
};

impl Kind {
    fn label(self) -> String {
        match self {
            Any => "value",
            Int => "integer",
            Nonnegative => "nonnegative integer",
            Positive => "positive integer",
            Number => "number",
            Probability => "probability from 0 to 1",
            Pitch => "MIDI key from 0 to 127",
            Stroke => "drum stroke or MIDI key",
            Bool => "Boolean",
            Text => "text",
            Symbol => "symbol",
            Frame => "modal frame",
            Tuning => "tuning",
            Transform => "transform",
            Pattern => "pattern",
            Bar => "bar number or one-bar pattern",
            Choices(_) => "one of the listed symbols",
            List(&Pitch) => "list of MIDI keys from 0 to 127",
            List(&Int | &Positive) => "list of integers",
            List(item) => return format!("list entries of type {}", item.label()),
            Tuple(items) => {
                let labels = items
                    .iter()
                    .map(|item| item.label())
                    .collect::<Vec<_>>()
                    .join(", ");
                return format!("tuple ({labels})");
            }
        }
        .into()
    }

    fn examples(self) -> &'static [&'static str] {
        match self {
            Int => &["0", "1", "2", "7", "12", "-12"],
            Nonnegative => &["0", "1", "2", "4", "8", "16"],
            Positive => &["1", "2", "3", "4", "8", "16"],
            Number => &["0.0", "0.25", "0.5", "1.0", "2.0"],
            Probability => &["0.25", "0.5", "0.75", "1.0", "0.0"],
            Pitch => &["48", "60", "64", "67", "72"],
            Stroke => &[":bd", ":sd", ":hh", "36"],
            Bool => &["true", "false"],
            Text => &["''"],
            Choices(values) => values,
            List(&Pitch) => &["[60, 64, 67]", "[48, 60]"],
            List(&Int) => &["[0, 1, 2]"],
            List(&Positive) => &["[1, 5, 9, 13]"],
            List(&Tuple([Int, Int])) => &["[(0, -3), (1, 2)]"],
            Tuple([Int, Int]) => &["(0, -3)"],
            Pattern => &["\"~\"", "\"60 ~ 67 ~\""],
            Bar => &["1", "4", "8", "\"60 ~ 67 ~\""],
            _ => &[],
        }
    }

    fn descend(self, path: &[ArgumentPart]) -> Kind {
        path.iter().fold(self, |kind, part| match (kind, part) {
            (List(item), ArgumentPart::List) => *item,
            (Tuple(items), ArgumentPart::Tuple(index)) => items.get(*index).copied().unwrap_or(Any),
            _ => Any,
        })
    }

    fn accepts_type(self, ty: &TypeExpr) -> bool {
        matches!(
            (self, kind_of_type(ty)),
            (
                Int | Nonnegative | Positive | Number | Probability | Pitch | Stroke | Bar,
                Int
            ) | (Bool, Bool)
                | (Text, Text)
                | (Symbol | Choices(_) | Frame | Tuning, Symbol)
                | (Pattern, Pattern)
                | (List(_), List(_))
                | (Any, _)
        )
    }

    fn accepts(self, value: &Expr) -> bool {
        match (self, value) {
            (
                Int | Nonnegative | Positive | Pitch | Bar,
                Expr::Number {
                    value,
                    is_float: false,
                    unit,
                },
            ) => {
                unit.is_empty()
                    && value.fract() == 0.0
                    && (!matches!(self, Positive) || *value > 0.0)
                    && (!matches!(self, Nonnegative | Bar) || *value >= 0.0)
                    && (!matches!(self, Pitch) || (0.0..=127.0).contains(value))
            }
            (Probability, Expr::Number { value, .. }) => (0.0..=1.0).contains(value),
            (Int | Number, Expr::Unary { operand, .. }) => self.accepts(operand),
            (List(item), Expr::ListExpr { items }) => items.iter().all(|value| item.accepts(value)),
            (Tuple(fields), Expr::TupleExpr { items }) => {
                fields.len() == items.len()
                    && fields
                        .iter()
                        .zip(items)
                        .all(|(kind, value)| kind.accepts(value))
            }
            (Number | Stroke, Expr::Number { .. })
            | (Text, Expr::StringLit { .. })
            | (Symbol, Expr::Symbol { .. })
            | (Pattern | Bar, Expr::MiniString { .. })
            | (Any, _) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
struct Parameter<'a> {
    name: &'a str,
    kind: Kind,
    optional: bool,
    keyword: bool,
    named_only: bool,
}

const fn arg(name: &str, kind: Kind) -> Parameter<'_> {
    Parameter {
        name,
        kind,
        optional: false,
        keyword: false,
        named_only: false,
    }
}

impl Parameter<'_> {
    const fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    const fn keyword(mut self) -> Self {
        self.keyword = true;
        self
    }

    const fn named(mut self) -> Self {
        self.keyword = true;
        self.named_only = true;
        self
    }

    fn label(self) -> String {
        let description = format!("{}: {}", self.name, self.kind.label());
        if self.optional {
            format!("[{description}]")
        } else {
            description
        }
    }
}

const SEED: Parameter<'_> = arg("seed", Nonnegative).optional().keyword();
const CHANCE: Parameter<'_> = arg("chance", Probability);
const NOTES: Parameter<'_> = arg("notes", List(&Pitch));
const VELOCITY: Parameter<'_> = arg("velocity", Positive);
const GRID: Parameter<'_> = arg("grid", Positive).optional();
const BAR_RANGE: [Parameter<'_>; 2] = [arg("start_bar", Int), arg("end_bar", Int)];

// The playback registry takes typed positional arguments. Keywords are
// marked only where the score evaluator handles them explicitly.
fn builtin_parameters(name: &str) -> Option<Vec<Parameter<'static>>> {
    let parameters: &[Parameter<'static>] = match name {
        "accent" => &[
            arg("velocity_offsets", List(&Int)),
            GRID,
            arg("strength", Probability).optional(),
        ],
        "approach" => &[
            arg("target_pos", Int),
            arg("offset", Int).optional(),
            VELOCITY.optional(),
            arg("duration", Positive).optional(),
            arg("every", Positive).optional(),
            arg("direction", Int).optional(),
        ],
        "channel" => &[arg("channel", Nonnegative)],
        "color" => &[NOTES, CHANCE, SEED],
        "delay" => &[
            arg("amount", Int),
            arg("unit", Choices(&[":bars", ":beats", ":ticks"])).optional(),
        ],
        "density" => &[
            NOTES,
            arg("grid", Positive),
            arg("density", Probability),
            VELOCITY,
            SEED,
        ],
        "euclid" => &[
            arg("hits", Nonnegative),
            arg("steps", Positive),
            arg("rotation", Int).optional(),
            arg("note", Pitch).optional(),
            VELOCITY.optional(),
        ],
        "fade_in" | "fade_out" => &[BAR_RANGE[0], BAR_RANGE[1], arg("min_velocity", Int)],
        "ghost" => &[
            arg("positions", List(&Int)),
            VELOCITY,
            GRID,
            arg("duration_ticks", Positive).optional(),
        ],
        "grace" => &[
            CHANCE,
            arg("interval", Int),
            arg("pre_ticks", Int).optional(),
            arg("velocity_drop", Int).optional(),
            arg("direction", Choices(&[":above", ":below", ":either"])).optional(),
            SEED,
        ],
        "humanize" => &[
            arg("timing_ticks", Nonnegative),
            arg("velocity_wobble", Nonnegative),
            SEED,
        ],
        "laya" => &[
            arg("numerator", Positive).keyword(),
            arg("denominator", Positive).optional().keyword(),
        ],
        "mode_walk" => &[
            arg("frame", Frame),
            arg("step", Int).optional().keyword(),
            SEED,
            arg("steps", Positive).optional().named(),
            arg("start", Pitch).optional().named(),
        ],
        "noise" => &[
            arg("target", Choices(&[":onset", ":pitch", ":velocity"])),
            arg("amplitude", Number).optional(),
            SEED,
        ],
        "note_walk" => &[
            arg("step", Positive),
            arg("low", Pitch).optional(),
            arg("high", Pitch).optional(),
            SEED,
        ],
        "octave" => &[arg("octaves", Int)],
        "onsets" => &[
            arg("mask", Any),
            arg("note", Pitch).optional(),
            VELOCITY.optional(),
        ],
        "ornament" => &[
            arg("family", Symbol),
            arg("tuning", Tuning).optional(),
            arg("depth", Number).optional(),
            arg("rate", Number).optional(),
            arg("steps", Positive).optional(),
            arg("bend_range", Number).optional(),
        ],
        "phrase" => &[
            arg("contour", Choices(&[":breathe", ":swell", ":accent_one"])),
            arg("length_bars", Positive).optional(),
            arg("strength", Probability).optional(),
        ],
        "punctuate" | "punctuation" => &[
            arg("strokes_or_recipe", Any),
            arg("bindings", List(&Tuple(&[Symbol, Pitch, Int]))).optional(),
            arg("strength", Probability).optional().keyword(),
        ],
        "push_pull" => &[arg("offsets", List(&Tuple(&[Int, Int]))), GRID],
        "quantize" => &[arg("frame", Frame)],
        "repeat" => &[arg("count", Positive)],
        "role" => &[
            arg("role", Symbol),
            arg("phases", List(&Int)).optional(),
            arg("rule", Any).optional(),
        ],
        "row" => &[
            arg("pitch_classes", List(&Int)),
            arg("ticks", List(&Int)).optional(),
            arg("register_floor", Pitch).optional(),
            arg("edo", Positive).optional(),
        ],
        "series" => &[
            arg("operation", Choices(&[":t", ":i", ":r", ":ri", ":m"])),
            arg("parameter", Int).optional(),
            arg("edo", Positive).optional(),
        ],
        "strip" => &BAR_RANGE,
        "swing" => &[arg("offset_ticks", Int), GRID],
        "transition" => &[arg("profile", Symbol), arg("logical_role", Symbol)],
        "transpose" => &[arg("pitch_steps", Int)],
        "velocity_arc" => &[
            BAR_RANGE[0],
            BAR_RANGE[1],
            arg("peak_bar", Int).optional(),
            arg("min_scale", Probability).optional(),
        ],
        "vinyl_drift" => &[arg("amount", Number), SEED],
        "scan" => &[
            arg("count", Positive).keyword(),
            arg("step", Transform).keyword(),
        ],
        "bar" => &[arg("position", Bar)],
        "beat" | "tick" => &[arg("position", Nonnegative)],
        "hits" => &[
            arg("positions", List(&Positive)),
            arg("pitch", Stroke).optional().named(),
            arg("steps", Positive).optional().named(),
            VELOCITY.optional().named(),
        ],
        "index" => &[arg("axis", Any), arg("label", Symbol)],
        "reindex" => &[arg("family", Any), arg("map", Any)],
        "compose_maps" => &[arg("first", Any), arg("second", Any)],
        "ordinal" => &[arg("index", Any)],
        "degree_grid" => &[arg("degrees", Any)],
        "handle" | "mask" => &[arg("handler_or_instance", Any), arg("body", Any)],
        "resume" => &[arg("value", Any)],
        "lens" => &[arg("get", Any), arg("put", Any)],
        "field_lens" => &[
            arg("field_or_witness", Any),
            arg("field", Symbol).optional(),
        ],
        "compose_lenses" => &[arg("outer", Any), arg("inner", Any)],
        "tabulate" => &[arg("axis", Any), arg("function", Any)],
        "view" => &[arg("lens", Any), arg("source", Any)],
        "set" | "over" => &[arg("lens", Any), arg("source", Any), arg("change", Any)],
        _ => return None,
    };
    Some(parameters.to_vec())
}

fn kind_of_type(ty: &TypeExpr) -> Kind {
    let Some(name) = ty.path.last() else {
        return Any;
    };
    match name.as_str() {
        "Integer" => Int,
        "Bool" => Bool,
        "String" => Text,
        "Symbol" => Symbol,
        "Pattern" => Pattern,
        "Transform" => Transform,
        "List"
            if ty
                .arguments
                .first()
                .is_some_and(|item| item.path == ["Integer"]) =>
        {
            List(&Int)
        }
        "List" => List(&Any),
        _ => Any,
    }
}

pub(super) struct ArgumentHints {
    pub items: Vec<Suggestion>,
    pub hint: String,
    pub fallback: Option<CompletionKind>,
}

pub(super) fn suggestions(
    call: &CallSite,
    program: Option<&Program>,
    components: &[CompletionRecord],
    cursor: usize,
    prefix: &str,
) -> Option<ArgumentHints> {
    let mut variadic = None;
    let parameters = authored_parameters(call, program)
        .or_else(|| builtin_parameters(&call.name))
        .or_else(|| {
            variadic = match call.name.as_str() {
                "compose" => Some(arg("transform", Transform)),
                "pattern" => Some(arg("bar", Pattern)),
                _ => None,
            };
            variadic.map(|_| Vec::new())
        })
        .or_else(|| package_parameters(call, program, components))?;
    let signature = if let Some(parameter) = variadic {
        format!("{}({}…)", call.name, parameter.label())
    } else {
        format!(
            "{}({})",
            call.name,
            parameters
                .iter()
                .map(|parameter| parameter.label())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let current = if let Some(keyword) = &call.keyword {
        parameters
            .iter()
            .find(|parameter| parameter.keyword && parameter.name == keyword)
            .copied()
    } else {
        parameters
            .iter()
            .filter(|parameter| !parameter.named_only)
            .nth(call.position)
            .copied()
            .or(variadic)
    };
    let mut items = Vec::new();
    if call.whole && call.path.is_empty() && call.keyword.is_none() {
        if call.name == "color" && call.only_argument && prefix.is_empty() && !call.editing_key {
            let mut item = Suggestion::named(
                "[60, 64, 67], 0.25",
                "Example",
                "Try a 25% chance of replacing each note with a key from this collection.",
            );
            item.name = Some("Pitch list and chance".into());
            items.push(item);
        }
        items.extend(
            parameters
                .iter()
                .enumerate()
                .filter(|(position, parameter)| {
                    parameter.keyword
                        && (parameter.named_only || *position >= call.position)
                        && !call.used_keywords.iter().any(|name| name == parameter.name)
                        && parameter.name.starts_with(prefix)
                })
                .filter(|(_, parameter)| {
                    call.name != "scan" || call.position == 0 || parameter.named_only
                })
                .map(|(_, parameter)| {
                    let insert = if call.editing_key {
                        parameter.name.into()
                    } else {
                        format!("{} = ", parameter.name)
                    };
                    let mut item = Suggestion::named(&insert, "Named argument", parameter.label());
                    item.name = Some(parameter.name.into());
                    item
                }),
        );
    }
    let Some(parameter) = current.filter(|_| !call.editing_key) else {
        return Some(ArgumentHints {
            items,
            hint: signature,
            fallback: None,
        });
    };
    let kind = parameter.kind.descend(&call.path);
    let hint = format!("{signature}\nEditing {} · {}", parameter.name, kind.label());
    items.extend(values(kind, prefix, parameter.name));
    if let Some(program) = program {
        if !matches!(kind, Any | Transform) {
            items.extend(crate::score_names::parameters(
                program,
                cursor,
                prefix,
                |ty| kind.accepts_type(ty),
            ));
        }
        items.extend(binding_values(program, cursor, kind, prefix));
    }
    let fallback = match kind {
        Transform => Some(CompletionKind::Transform),
        Any => Some(CompletionKind::Expression),
        _ => None,
    };
    Some(ArgumentHints {
        items,
        hint,
        fallback,
    })
}

fn authored_parameters<'a>(
    call: &CallSite,
    program: Option<&'a Program>,
) -> Option<Vec<Parameter<'a>>> {
    let mut statements = program?.statements.as_slice();
    let mut parts = call.name.split('.');
    let mut name = parts.next()?;
    if call.style != CallStyle::Operation {
        for next in parts {
            statements = statements.iter().find_map(|statement| match statement {
                Stmt::ModuleDecl {
                    name: module, body, ..
                } if module == name => Some(body.as_slice()),
                _ => None,
            })?;
            name = next;
        }
    }
    statements.iter().find_map(|statement| match statement {
        Stmt::EffectDecl {
            instance,
            operation,
            parameters,
            ..
        } if call.style == CallStyle::Operation
            && call.name.split_once('.') == Some((instance.as_str(), operation.as_str())) =>
        {
            Some(
                parameters
                    .iter()
                    .map(|ty| arg("value", kind_of_type(ty)))
                    .collect(),
            )
        }
        Stmt::ValueDecl {
            name: binding,
            value,
            ..
        }
        | Stmt::LetDecl {
            name: binding,
            value,
            ..
        } if call.style != CallStyle::Operation && binding == name => {
            let params = match statement {
                Stmt::ValueDecl { params, .. } if !params.is_empty() => params,
                _ => match value {
                    Expr::Lambda { params, .. } => params,
                    _ => return None,
                },
            };
            Some(
                params
                    .iter()
                    .map(|parameter| {
                        arg(
                            &parameter.name,
                            parameter.annotation.as_ref().map_or(Any, kind_of_type),
                        )
                    })
                    .collect(),
            )
        }
        _ => None,
    })
}

fn package_parameters<'a>(
    call: &CallSite,
    program: Option<&Program>,
    components: &'a [CompletionRecord],
) -> Option<Vec<Parameter<'a>>> {
    let imports = program?
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::UseDecl(import) => Some(import),
            _ => None,
        });
    for import in imports {
        let id = import.package.join(".");
        let found = components.iter().find(|component| {
            if component.package != id {
                return false;
            }
            let name = component.key.rsplit('.').next().unwrap_or(&component.key);
            if let Some((namespace, member)) = call.name.rsplit_once('.') {
                let qualifier = if import.alias.is_empty() {
                    import.package.last().map(String::as_str)
                } else {
                    Some(import.alias.as_str())
                };
                member == name && qualifier == Some(namespace)
            } else {
                call.name == name && import.exposing.iter().any(|exposed| exposed == name)
            }
        });
        if let Some(component) = found {
            return Some(
                component
                    .parameters
                    .iter()
                    .map(|parameter| {
                        let kind = match parameter.value_kind.as_str() {
                            "integer" => Int,
                            "boolean" => Bool,
                            "text" => Text,
                            _ => Any,
                        };
                        let mut spec = arg(&parameter.key, kind);
                        spec.optional = !parameter.required;
                        spec
                    })
                    .collect(),
            );
        }
    }
    None
}

fn values(kind: Kind, prefix: &str, parameter: &str) -> Vec<Suggestion> {
    let candidates: Vec<String> = match kind {
        Frame => neume_genres::MODAL_FRAMES
            .keys()
            .map(|name| format!(":{name}"))
            .collect(),
        Tuning => neume_synth::BUILTIN_TUNING_NAMES
            .iter()
            .map(|name| {
                if name.starts_with(|character: char| character.is_ascii_digit()) {
                    format!("'{name}'")
                } else {
                    format!(":{name}")
                }
            })
            .collect(),
        _ => kind
            .examples()
            .iter()
            .map(|value| (*value).into())
            .collect(),
    };
    let mut items: Vec<_> = candidates
        .into_iter()
        .filter(|value| {
            value.trim_start_matches([':', '\'']).starts_with(prefix) || value.starts_with(prefix)
        })
        .map(|value| {
            Suggestion::named(
                &value,
                "Argument value",
                format!("Supply {parameter} as {}.", kind.label()),
            )
        })
        .collect();
    if matches!(kind, Frame) {
        items.sort_by(|a, b| a.insert.cmp(&b.insert));
    }
    items
}

fn binding_values(program: &Program, cursor: usize, kind: Kind, prefix: &str) -> Vec<Suggestion> {
    if matches!(kind, Any | Transform) {
        return Vec::new();
    }
    program
        .statements
        .iter()
        .filter_map(|statement| {
            let (name, value) = match statement {
                Stmt::LetDecl { name, value, .. } => (name, value),
                Stmt::ValueDecl {
                    name,
                    value,
                    params,
                    ..
                } if params.is_empty() => (name, value),
                _ => return None,
            };
            (statement.span().start as usize <= cursor
                && name.starts_with(prefix)
                && kind.accepts(value))
            .then(|| {
                Suggestion::named(
                    name,
                    "Score binding",
                    format!("Use this {} from the score.", kind.label()),
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_registered_pattern_transform_has_argument_help() {
        let root = neume_standard::standard().unwrap();
        for name in root.transform_registry().registered_names() {
            let name = name.as_str();
            assert!(super::builtin_parameters(name).is_some(), "{name}");
        }
    }
}
