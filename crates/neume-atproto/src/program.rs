//! An interchange codec for the Neume syntax tree using AT Protocol Lexicons.
//!
//! Structs are Lexicon objects. Enum objects hold a `node` field whose open
//! union is discriminated by `$type`. A Lexicon ref can point to the containing
//! object, so recursive expression and statement types can share definitions.
//! Source spans and unedited mini-notation spelling survive a round trip.
//! Editing a mini-notation tree yields a new literal on decode.

use neume_app::document::MAX_SOURCE_BYTES;
use neume_dsl::mini::parse_mini_ast;
use serde_json::{Map, Value};

use crate::Error;

const PROGRAM_LEXICONS: &[&str] = &[
    include_str!("../lexicons/org.neumelang.program.defs.json"),
    include_str!("../lexicons/org.neumelang.program.statement.json"),
    include_str!("../lexicons/org.neumelang.program.expression.json"),
];
const MAX_NESTING: usize = 96;

/// Return the checked Lexicon documents needed to read the program object.
pub fn program_lexicons() -> Result<Vec<Value>, Error> {
    PROGRAM_LEXICONS
        .iter()
        .map(|document| Ok(serde_json::from_str(document)?))
        .collect()
}

/// Encode a Neume program with the `org.neumelang.program.defs#program` schema.
///
/// A program that exceeds the codec's nesting limit, contains a non-finite
/// number, or contains invalid mini-notation cannot be encoded.
pub fn encode_program(program: &Program) -> Result<Value, Error> {
    program.to_wire(0)
}

/// Decode a typed program without opening resources or evaluating its source.
///
/// Unknown union variants and fields are rejected because the current Rust AST
/// cannot represent them. The AT Protocol record can still be retained as data.
pub fn decode_program(value: &Value) -> Result<Program, Error> {
    Program::from_wire(value, 0)
}

fn invalid(detail: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("typed program: {detail}"))
}

fn bounded_string(value: &Value) -> Result<&str, Error> {
    let text = value.as_str().ok_or_else(|| invalid("expected a string"))?;
    if text.len() > MAX_SOURCE_BYTES {
        return Err(invalid("string exceeds the source byte limit"));
    }
    Ok(text)
}

fn check_nesting(depth: usize) -> Result<(), Error> {
    if depth > MAX_NESTING {
        return Err(invalid("nesting exceeds 96 levels"));
    }
    Ok(())
}

fn object(value: &Value, depth: usize) -> Result<&Map<String, Value>, Error> {
    check_nesting(depth)?;
    value
        .as_object()
        .ok_or_else(|| invalid("expected an object"))
}

fn check_fields(
    value: &Map<String, Value>,
    names: &[&str],
    discriminator: bool,
    mini_tree: bool,
) -> Result<(), Error> {
    for key in value.keys() {
        let known = names.contains(&key.as_str())
            || discriminator && key == "$type"
            || mini_tree && key == "tree";
        if !known {
            return Err(invalid(format_args!("unrecognized field '{key}'")));
        }
    }
    Ok(())
}

fn field<'a>(value: &'a Map<String, Value>, key: &str) -> Result<&'a Value, Error> {
    value
        .get(key)
        .ok_or_else(|| invalid(format_args!("missing field '{key}'")))
}

trait Wire: Sized {
    fn to_wire(&self, depth: usize) -> Result<Value, Error>;
    fn from_wire(value: &Value, depth: usize) -> Result<Self, Error>;

    fn absent_value() -> Option<Self> {
        None
    }

    fn write_field(
        &self,
        parent: &mut Map<String, Value>,
        key: &str,
        depth: usize,
    ) -> Result<(), Error> {
        check_nesting(depth + 1)?;
        parent.insert(key.to_owned(), self.to_wire(depth + 1)?);
        Ok(())
    }

    fn read_field(parent: &Map<String, Value>, key: &str, depth: usize) -> Result<Self, Error> {
        check_nesting(depth + 1)?;
        if let Some(value) = parent.get(key) {
            Self::from_wire(value, depth + 1)
        } else {
            Self::absent_value().ok_or_else(|| invalid(format_args!("missing field '{key}'")))
        }
    }
}

impl Wire for String {
    fn to_wire(&self, _: usize) -> Result<Value, Error> {
        if self.len() > MAX_SOURCE_BYTES {
            return Err(invalid("string exceeds the source byte limit"));
        }
        Ok(Value::String(self.clone()))
    }
    fn from_wire(value: &Value, _: usize) -> Result<Self, Error> {
        bounded_string(value).map(str::to_owned)
    }
}

impl Wire for bool {
    fn to_wire(&self, _: usize) -> Result<Value, Error> {
        Ok(Value::Bool(*self))
    }
    fn from_wire(value: &Value, _: usize) -> Result<Self, Error> {
        value.as_bool().ok_or_else(|| invalid("expected a boolean"))
    }
}

macro_rules! wire_integers {
    ($($ty:ty),+ $(,)?) => {$ (
        impl Wire for $ty {
            fn to_wire(&self, _: usize) -> Result<Value, Error> {
                Ok(Value::from(*self))
            }
            fn from_wire(value: &Value, _: usize) -> Result<Self, Error> {
                value.as_i64().and_then(|integer| Self::try_from(integer).ok())
                    .ok_or_else(|| invalid(concat!("expected an integer in the ", stringify!($ty), " range")))
            }
        }
    )+};
}
wire_integers!(u8, u16, u32, i32);

macro_rules! wire_decimal {
    ($ty:ty, $limit:literal, $valid:expr) => {
        impl Wire for $ty {
            fn to_wire(&self, _: usize) -> Result<Value, Error> {
                if !($valid)(*self) {
                    return Err(invalid("number must be finite"));
                }
                Ok(Value::String(self.to_string()))
            }
            fn from_wire(value: &Value, _: usize) -> Result<Self, Error> {
                let source = value
                    .as_str()
                    .ok_or_else(|| invalid("expected a decimal string"))?;
                if source.len() > $limit {
                    return Err(invalid("decimal string exceeds its length limit"));
                }
                let parsed = source.parse::<Self>().map_err(|_| {
                    invalid(concat!("invalid ", stringify!($ty), " decimal string"))
                })?;
                if !($valid)(parsed) || parsed.to_string() != source {
                    return Err(invalid(concat!(
                        "expected a finite canonical ",
                        stringify!($ty),
                        " decimal string"
                    )));
                }
                Ok(parsed)
            }
        }
    };
}
wire_decimal!(u64, 20, |_| true);
wire_decimal!(i64, 20, |_| true);
wire_decimal!(usize, 20, |_| true);
wire_decimal!(f32, 64, f32::is_finite);
wire_decimal!(f64, 350, f64::is_finite);

impl<T: Wire> Wire for Box<T> {
    fn to_wire(&self, depth: usize) -> Result<Value, Error> {
        (**self).to_wire(depth)
    }
    fn from_wire(value: &Value, depth: usize) -> Result<Self, Error> {
        T::from_wire(value, depth).map(Box::new)
    }
}

impl<T: Wire> Wire for Option<T> {
    fn to_wire(&self, depth: usize) -> Result<Value, Error> {
        self.as_ref()
            .ok_or_else(|| invalid("optional values must be omitted"))?
            .to_wire(depth)
    }
    fn from_wire(value: &Value, depth: usize) -> Result<Self, Error> {
        T::from_wire(value, depth).map(Some)
    }
    fn write_field(
        &self,
        parent: &mut Map<String, Value>,
        key: &str,
        depth: usize,
    ) -> Result<(), Error> {
        if let Some(item) = self {
            item.write_field(parent, key, depth)?;
        }
        Ok(())
    }
    fn read_field(parent: &Map<String, Value>, key: &str, depth: usize) -> Result<Self, Error> {
        if !parent.contains_key(key) {
            return Ok(None);
        }
        T::read_field(parent, key, depth).map(Some)
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn to_wire(&self, depth: usize) -> Result<Value, Error> {
        check_nesting(depth + 1)?;
        self.iter()
            .map(|item| item.to_wire(depth + 1))
            .collect::<Result<_, _>>()
            .map(Value::Array)
    }
    fn from_wire(value: &Value, depth: usize) -> Result<Self, Error> {
        check_nesting(depth + 1)?;
        value
            .as_array()
            .ok_or_else(|| invalid("expected an array"))?
            .iter()
            .map(|item| T::from_wire(item, depth + 1))
            .collect()
    }
}

macro_rules! wire_pair {
    ($first:ty, $second:ty, $left:literal, $right:literal) => {
        impl Wire for ($first, $second) {
            fn to_wire(&self, depth: usize) -> Result<Value, Error> {
                check_nesting(depth)?;
                let mut data = Map::new();
                self.0.write_field(&mut data, $left, depth)?;
                self.1.write_field(&mut data, $right, depth)?;
                Ok(Value::Object(data))
            }
            fn from_wire(value: &Value, depth: usize) -> Result<Self, Error> {
                let data = object(value, depth)?;
                check_fields(data, &[$left, $right], false, false)?;
                Ok((
                    Wire::read_field(data, $left, depth)?,
                    Wire::read_field(data, $right, depth)?,
                ))
            }
        }
    };
}

// The bounded wire recursion also applies before parsing a mini literal.
// Count bracket and suffix nesting without constructing a second mini tree.
fn check_mini_nesting(source: &str) -> Result<(), Error> {
    fn is_space(byte: u8) -> bool {
        matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
    }
    fn is_special(byte: u8) -> bool {
        matches!(byte, b'[' | b']' | b'*' | b'/' | b'@' | b'~')
    }
    let mut reader = source.bytes().peekable();
    let mut groups: Vec<usize> = Vec::new();
    let mut current = 0;
    let mut expects_count = false;
    while let Some(byte) = reader.next() {
        match byte {
            byte if is_space(byte) => continue,
            b'[' => {
                groups.push(0);
                current = 0;
            }
            b']' => current = groups.pop().unwrap_or(0) + 1,
            b'*' | b'/' | b'@' => {
                current += 1;
                expects_count = true;
            }
            b'~' => current = 1,
            _ => {
                while reader
                    .peek()
                    .is_some_and(|&next| !is_space(next) && !is_special(next))
                {
                    reader.next();
                }
                if !expects_count {
                    current = 1;
                }
                expects_count = false;
            }
        }
        check_nesting(groups.len() + current)?;
        if let Some(maximum) = groups.last_mut() {
            *maximum = (*maximum).max(current);
        }
    }
    Ok(())
}

fn checked_mini(source: &str) -> Result<MiniNode, Error> {
    check_mini_nesting(source)?;
    parse_mini_ast(source).map_err(invalid)
}

fn clear_mini_offsets(node: &mut MiniNode) {
    match node {
        MiniNode::Token { byte, text: _ } | MiniNode::Hole { byte, degree: _ } => *byte = 0,
        MiniNode::Group(children) => children.iter_mut().for_each(clear_mini_offsets),
        MiniNode::Repeat(child, _) | MiniNode::Slow(child, _) | MiniNode::Elongate(child, _) => {
            clear_mini_offsets(child);
        }
        MiniNode::Rest => {}
    }
}

fn write_mini_group(children: &[MiniNode], target: &mut String) {
    for (index, child) in children.iter().enumerate() {
        if index != 0 {
            target.push(' ');
        }
        write_mini_node(child, target);
    }
}

fn write_mini_node(node: &MiniNode, target: &mut String) {
    match node {
        MiniNode::Token { text, byte: _ } => target.push_str(text),
        MiniNode::Hole { degree, byte: _ } => target.push_str(if *degree { "?d" } else { "?" }),
        MiniNode::Rest => target.push('~'),
        MiniNode::Group(children) => {
            target.push('[');
            write_mini_group(children, target);
            target.push(']');
        }
        MiniNode::Repeat(child, count)
        | MiniNode::Slow(child, count)
        | MiniNode::Elongate(child, count) => {
            write_mini_node(child, target);
            target.push(match node {
                MiniNode::Repeat(_, _) => '*',
                MiniNode::Slow(_, _) => '/',
                _ => '@',
            });
            target.push_str(&count.to_string());
        }
    }
}

fn same_mini_syntax(expected: &MiniNode, source: &str) -> bool {
    checked_mini(source).is_ok_and(|mut parsed| {
        clear_mini_offsets(&mut parsed);
        &parsed == expected
    })
}

fn decode_mini(node: &Map<String, Value>, depth: usize) -> Result<String, Error> {
    let mut tree = MiniNode::read_field(node, "tree", depth)?;
    clear_mini_offsets(&mut tree);
    if let Some(value) = node.get("source") {
        let hint = bounded_string(value)?;
        if same_mini_syntax(&tree, hint) {
            return Ok(hint.to_owned());
        }
    }
    let MiniNode::Group(children) = &tree else {
        return Err(invalid("the mini tree root must be a group"));
    };
    let mut source = String::new();
    write_mini_group(children, &mut source);
    if source.len() > MAX_SOURCE_BYTES || !same_mini_syntax(&tree, &source) {
        return Err(invalid("mini tree cannot be written as a mini literal"));
    }
    Ok(source)
}

macro_rules! wire_pattern {
    (named, [$($path:tt)+], {$($field:ident),*}) => { $($path)+ { $($field),* } };
    (tuple, [$($path:tt)+], {$($field:ident),*}) => { $($path)+ ( $($field),* ) };
    (unit, [$($path:tt)+], {}) => { $($path)+ };
}

macro_rules! wire_value {
    (named, [$($path:tt)+], {$($field:ident: $value:expr),*}) => { $($path)+ { $($field: $value),* } };
    (tuple, [$($path:tt)+], {$($field:ident: $value:expr),*}) => { $($path)+ ( $($value),* ) };
    (unit, [$($path:tt)+], {}) => { $($path)+ };
}

macro_rules! wire_empty_span {
    (required) => {};
    (optional_span) => {
        fn absent_value() -> Option<Self> {
            Some(Self::default())
        }
    };
}

macro_rules! wire_struct {
    ($ty:ident, $shape:ident, $presence:ident, {$($field:ident: $name:literal),*}) => {
        impl Wire for $ty {
            wire_empty_span!($presence);

            fn to_wire(&self, depth: usize) -> Result<Value, Error> {
                check_nesting(depth)?;
                let wire_pattern!($shape, [Self], {$($field),*}) = self;
                let mut data = Map::new();
                $($field.write_field(&mut data, $name, depth)?;)*
                Ok(Value::Object(data))
            }
            fn from_wire(value: &Value, depth: usize) -> Result<Self, Error> {
                let data = object(value, depth)?;
                check_fields(data, &[$($name),*], false, false)?;
                Ok(wire_value!($shape, [Self], {$($field: Wire::read_field(data, $name, depth)?),*}))
            }
        }
    };
}

macro_rules! wire_project {
    (write, plain, $node:ident, $depth:ident, $($field:ident),*) => {};
    (write, mini, $node:ident, $depth:ident, $source:ident) => {
        checked_mini($source)?.write_field(&mut $node, "tree", $depth)?;
    };
    (write, mini_leaf, $node:ident, $depth:ident, $($field:ident),*) => {};
    (read, plain, $node:ident, $depth:ident, $names:expr) => {
        check_fields($node, $names, true, false)?;
    };
    (read, mini, $node:ident, $depth:ident, $names:expr) => {
        check_fields($node, $names, true, true)?;
    };
    (read, mini_leaf, $node:ident, $depth:ident, $names:expr) => {
        check_fields($node, $names, true, false)?;
    };
}

macro_rules! wire_decode_field {
    (mini, $node:ident, $depth:ident, source, $key:literal) => {
        decode_mini($node, $depth)?
    };
    (mini_leaf, $node:ident, $depth:ident, byte, $key:literal) => {
        Option::<usize>::read_field($node, $key, $depth)?.unwrap_or_default()
    };
    ($projection:ident, $node:ident, $depth:ident, $name:ident, $key:literal) => {
        Wire::read_field($node, $key, $depth)?
    };
}

macro_rules! wire_enum {
    ($ty:ident { $($case:ident, $shape:ident, $projection:ident, $tag:literal, {$($field:ident: $name:literal),*},)* }) => {
        impl Wire for $ty {
            #[allow(clippy::too_many_lines)]
            fn to_wire(&self, depth: usize) -> Result<Value, Error> {
                let depth = depth + 1;
                check_nesting(depth)?;
                let mut node = Map::new();
                let tag = match self {
                    $(wire_pattern!($shape, [Self::$case], {$($field),*}) => {
                        $($field.write_field(&mut node, $name, depth)?;)*
                        wire_project!(write, $projection, node, depth, $($field),*);
                        $tag
                    },)*
                };
                node.insert("$type".to_owned(), Value::String(tag.to_owned()));
                Ok(Value::Object(Map::from_iter([("node".to_owned(), Value::Object(node))])))
            }
            #[allow(clippy::too_many_lines)]
            fn from_wire(value: &Value, depth: usize) -> Result<Self, Error> {
                let data = object(value, depth)?;
                check_fields(data, &["node"], false, false)?;
                let depth = depth + 1;
                let node = object(field(data, "node")?, depth)?;
                let tag = field(node, "$type")?.as_str().ok_or_else(|| invalid("expected a union discriminator"))?;
                match tag {
                    $($tag => {
                        wire_project!(read, $projection, node, depth, &[$($name),*]);
                        Ok(wire_value!($shape, [Self::$case], {$($field: wire_decode_field!($projection, node, depth, $field, $name)),*}))
                    },)*
                    _ => Err(invalid(format_args!("unsupported {} discriminator '{tag}'", stringify!($ty)))),
                }
            }
        }
    };
}

include!("program_generated.rs");

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    fn visit_examples(path: &Path, count: &mut usize) {
        let mut paths: Vec<_> = std::fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        paths.sort();
        for example in paths {
            if example.is_dir() {
                visit_examples(&example, count);
            } else if example
                .extension()
                .is_some_and(|extension| extension == "neu")
            {
                let source = std::fs::read_to_string(&example).unwrap();
                let program = neume_dsl::parse(&source)
                    .unwrap_or_else(|error| panic!("{}: {error}", example.display()));
                let encoded = encode_program(&program)
                    .unwrap_or_else(|error| panic!("{}: {error}", example.display()));
                let decoded = decode_program(&encoded)
                    .unwrap_or_else(|error| panic!("{}: {error}", example.display()));
                assert_eq!(decoded, program, "{}", example.display());
                assert_eq!(
                    encode_program(&decoded).unwrap(),
                    encoded,
                    "{}",
                    example.display()
                );
                *count += 1;
            }
        }
    }

    #[test]
    fn round_trips_the_book_score_corpus() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/book");
        let mut count = 0;
        visit_examples(&root, &mut count);
        assert!(count >= 80, "tested {count} examples");
    }

    #[test]
    fn program_records_round_trip_optional_match_guards() {
        for arm in ["n -> \"60\"", "n if n >= 2 -> \"60\""] {
            let source = format!("voice lead on default = match 2 with\n    {arm}\n");
            let program = neume_dsl::parse(&source).unwrap();
            assert_eq!(
                decode_program(&encode_program(&program).unwrap()).unwrap(),
                program
            );
        }
    }

    #[test]
    fn program_records_round_trip_typed_definitions_and_drafts() {
        for source in [
            include_str!("../../../examples/small/structure/typed_variations.neu"),
            include_str!("../../../examples/small/structure/phrase_choices.neu"),
            include_str!("../../../examples/small/structure/indexed_tuning.neu"),
            include_str!("../../../examples/small/effects/checked_delay.neu"),
            include_str!("../../../examples/small/effects/open_delay.neu"),
            include_str!("../../../examples/small/effects/stateful_delay.neu"),
            include_str!("../../../examples/small/effects/branching_phrase.neu"),
            include_str!("../../../examples/small/effects/layered_delay.neu"),
            include_str!("../../../examples/small/effects/masked_delay.neu"),
            include_str!("../../../examples/small/effects/override_delay.neu"),
            include_str!("../../../examples/small/effects/foreign_delay.neu"),
            include_str!("../../../examples/small/effects/law_checked_delay.neu"),
            include_str!("../../../examples/small/performance/call_and_weave.neu"),
            include_str!("../../../examples/small/performance/lens_call_and_weave.neu"),
            include_str!("../../../examples/small/performance/yaman_lens_response.neu"),
            include_str!("../../../examples/small/performance/two_knob_phrases.neu"),
            include_str!("../../../examples/small/performance/downbeat_reply.neu"),
            "helper(settings: {copies: Integer | rest}) = (?count: Integer)\nvoice lead on default = ?motif\n",
        ] {
            let program = neume_dsl::parse(source).unwrap();
            let encoded = encode_program(&program).unwrap();
            let decoded = decode_program(&encoded).unwrap();
            assert_eq!(neume_dsl::unparse(&decoded), neume_dsl::unparse(&program));
            assert_eq!(encode_program(&decoded).unwrap(), encoded);
        }
    }

    #[test]
    fn preserves_wide_integers_and_numeric_precision_in_disjoint_variants() {
        let source_span = Span::new(6, 23);
        let program = Program {
            statements: vec![Stmt::BusDecl {
                span: source_span,
                name: "bus".into(),
                body: BusBody::Projection(Expr::Fraction {
                    numerator: i64::MIN,
                    denominator: i64::MAX,
                }),
                attrs: vec![
                    AttrEntry {
                        key: "bare".into(),
                        value: AttrValue::Bare("hint".into()),
                    },
                    AttrEntry {
                        key: "string".into(),
                        value: AttrValue::String("hint".into()),
                    },
                    AttrEntry {
                        key: "float".into(),
                        value: AttrValue::Float(-0.0),
                    },
                    AttrEntry {
                        key: "subnormal".into(),
                        value: AttrValue::Float(f64::from_bits(1)),
                    },
                    AttrEntry {
                        key: "maximum".into(),
                        value: AttrValue::Float(f64::MAX),
                    },
                ],
            }],
        };
        let encoded = encode_program(&program).unwrap();
        let bus = &encoded["statements"][0]["node"];
        assert_eq!(bus["span"], json!({"start": 6, "end": 23}));
        let projection = &bus["body"]["node"];
        assert_eq!(
            projection["$type"],
            "org.neumelang.program.defs#busBodyProjection"
        );
        let fraction = &projection["expression"]["node"];
        assert_eq!(
            fraction["$type"],
            "org.neumelang.program.expression#fraction"
        );
        assert_eq!(fraction["numerator"], i64::MIN.to_string());
        assert_eq!(fraction["denominator"], i64::MAX.to_string());
        let attrs = bus["attrs"].as_array().unwrap();
        assert_ne!(attrs[0]["value"], attrs[1]["value"]);
        assert_eq!(attrs[2]["value"]["node"]["value"], "-0");
        let reconstructed = decode_program(&encoded).unwrap();
        // Derived AST equality ignores spans and cannot distinguish signed zero.
        assert_eq!(encode_program(&reconstructed).unwrap(), encoded);
    }

    #[test]
    fn reconstructs_a_mini_literal_after_a_tree_only_edit() {
        let source = "voice pulse on synth = \"  [bd ~ ]*2 sn\"\n";
        let program = neume_dsl::parse(source).unwrap();
        let mut encoded = encode_program(&program).unwrap();
        assert_eq!(decode_program(&encoded).unwrap(), program);
        let mini = &mut encoded["statements"][0]["node"]["body"]["node"];
        assert_eq!(mini["source"], "  [bd ~ ]*2 sn");
        let token = &mut mini["tree"]["node"]["children"][1]["node"];
        token["text"] = json!("cp");
        token.as_object_mut().unwrap().remove("byte");
        let expected = neume_dsl::parse("voice pulse on synth = \"[bd ~]*2 cp\"\n").unwrap();
        assert_eq!(decode_program(&encoded).unwrap(), expected);
        encoded["statements"][0]["node"]
            .as_object_mut()
            .unwrap()
            .remove("span");
        assert!(
            decode_program(&encoded).unwrap().statements[0]
                .span()
                .is_empty()
        );
        encoded["statements"][0]["node"]["body"]["node"]
            .as_object_mut()
            .unwrap()
            .remove("source");
        assert_eq!(decode_program(&encoded).unwrap(), expected);
    }

    #[test]
    fn rejects_unknown_variants_and_non_finite_numbers() {
        let source = "let value = 0.5\n";
        let program = neume_dsl::parse(source).unwrap();
        let encoded = encode_program(&program).unwrap();
        for invalid in [json!("Infinity"), json!("NaN"), json!("00.5"), json!(0.5)] {
            let mut changed = encoded.clone();
            changed["statements"][0]["node"]["value"]["node"]["value"] = invalid;
            assert!(decode_program(&changed).is_err());
        }
        let mut changed = encoded;
        changed["statements"][0]["node"]["$type"] =
            json!("org.neumelang.program.statement#unknown");
        assert!(decode_program(&changed).is_err());
        let mut non_finite = program;
        let Stmt::LetDecl { value, .. } = &mut non_finite.statements[0] else {
            panic!("fixture must declare a binding");
        };
        let Expr::Number { value, .. } = value else {
            panic!("fixture must contain a number");
        };
        *value = f64::INFINITY;
        assert!(encode_program(&non_finite).is_err());
    }

    #[test]
    fn panproto_reflects_the_recursive_program_bundle() {
        let documents = program_lexicons().unwrap();
        let graph =
            panproto_protocols::web_document::atproto::parse_lexicon_bundle(&documents).unwrap();
        assert!(graph.vertex("org.neumelang.program.defs#program").is_some());
        assert!(
            graph
                .vertex("org.neumelang.program.expression#expr")
                .is_some()
        );
    }
}
