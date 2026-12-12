//! Cursor lookahead for the active .neu parser, including unfinished source.

use std::collections::BTreeSet;

use tree_sitter::{Language, Node, Parser};

use crate::ast::Program;
use crate::walk::parse_tree_with_work_limit;

const MAX_COMPLETION_WORK: u32 = 6_000;
const INVALID_STATE: u16 = u16::MAX;
const ARGUMENT_PROBE: &str = "completion_probe";

/// One container traversed from a call argument to the editor cursor.
#[derive(Debug, PartialEq, Eq)]
pub enum ArgumentPart {
    /// A list element.
    List,
    /// A tuple field and its zero-based position.
    Tuple(usize),
}

/// The grammatical use of a name at a completion site.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum CallStyle {
    /// An ordinary expression call.
    Function,
    /// A typed effect request.
    Operation,
    /// A stage of a bus projection, which can host an audio insert.
    BusStage,
    /// The name of a bus projection stage.
    BusStageName,
    /// Parameters of an `fx` insert.
    Insert,
    /// Parameters of a send return.
    Send,
    /// The effect name in an `fx` declaration.
    InsertName,
    /// The effect name in a `send` declaration.
    SendName,
}

/// An argument slot located by the grammar, even in an unfinished call.
#[derive(Debug, PartialEq, Eq)]
pub struct CallSite {
    /// Name or qualified name of the callable.
    pub name: String,
    /// Zero-based position among positional arguments.
    pub position: usize,
    /// Keyword for the value being supplied, if present.
    pub keyword: Option<String>,
    /// The cursor is editing a keyword before an existing equals sign.
    pub editing_key: bool,
    /// Other supplied keywords, in source order.
    pub used_keywords: Vec<String>,
    /// Nested collection elements, from the argument toward the cursor.
    pub path: Vec<ArgumentPart>,
    /// This argument is a single value with no surrounding expression.
    pub whole: bool,
    /// The current argument is the only one in the call.
    pub only_argument: bool,
    /// How the callable is used.
    pub style: CallStyle,
}

/// Locate a call argument by placing a probe in the edited token.
///
/// The complete draft preserves arguments after the cursor. A second
/// attempt closes unfinished delimiters and uses only the source up to
/// the cursor. Both attempts use the active grammar to find the owner.
#[must_use]
pub fn call_at_cursor(source: &str, start: usize, end: usize) -> Option<CallSite> {
    let before = source.get(..start)?;
    let after = source.get(end..)?;
    let line = before.rsplit('\n').next()?.trim_start();
    let effect_chain = (line.starts_with("fx ") || line.starts_with("send ")) && line.contains(':');
    if start > end || (!before.contains('(') && !effect_chain && !line.starts_with("bus ")) {
        return None;
    }
    let mut parser = Parser::new();
    parser.set_language(&neume_grammar::LANGUAGE.into()).ok()?;
    let mut probe = String::with_capacity(source.len() + ARGUMENT_PROBE.len());
    probe.push_str(before);
    probe.push_str(ARGUMENT_PROBE);
    probe.push_str(after);
    if let Some(call) = probe_call(&mut parser, &probe, start) {
        return Some(call);
    }
    if effect_chain {
        parser.reset();
        probe.insert_str(start + ARGUMENT_PROBE.len(), "=0");
        if let Some(mut call) = probe_call(&mut parser, &probe, start) {
            call.editing_key = false;
            return Some(call);
        }
    }
    let closers = open_delimiters(before);
    if closers.is_empty() {
        return None;
    }
    parser.reset();
    probe.truncate(start + ARGUMENT_PROBE.len());
    probe.extend(closers.into_iter().rev());
    probe.push('\n');
    probe_call(&mut parser, &probe, start)
}

fn probe_call(parser: &mut Parser, source: &str, offset: usize) -> Option<CallSite> {
    let tree = parse_tree_with_work_limit(parser, source, MAX_COMPLETION_WORK).ok()?;
    let mut node = tree
        .root_node()
        .descendant_for_byte_range(offset, offset + ARGUMENT_PROBE.len())?;
    let mut path = Vec::new();
    let mut whole = node.start_byte() == offset && node.end_byte() == offset + ARGUMENT_PROBE.len();
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "call_expr"
            | "invoke_expr"
            | "pattern_call_expr"
            | "labeled_stochastic_call_expr"
            | "perform_expr" => {
                let mut children = parent.walk();
                let args: Vec<_> = parent
                    .children_by_field_name("args", &mut children)
                    .filter(|child| child.is_named() && !child.is_extra())
                    .collect();
                if let Some(index) = args.iter().position(|arg| *arg == node) {
                    let name = ["func", "op", "callee"]
                        .into_iter()
                        .find_map(|field| parent.child_by_field_name(field))?;
                    let key = node.child_by_field_name("key");
                    let editing_key = key.is_some_and(|key| key.start_byte() == offset);
                    let keyword = (!editing_key)
                        .then(|| key.and_then(|key| node_text(key, source)))
                        .flatten();
                    path.reverse();
                    return Some(CallSite {
                        name: node_text(name, source)?.to_owned(),
                        position: args[..index]
                            .iter()
                            .filter(|arg| arg.kind() != "kwarg")
                            .count(),
                        keyword: keyword.map(str::to_owned),
                        editing_key,
                        used_keywords: args
                            .iter()
                            .enumerate()
                            .filter(|(other, _)| *other != index)
                            .filter_map(|(_, arg)| {
                                node_text(arg.child_by_field_name("key")?, source)
                                    .map(str::to_owned)
                            })
                            .collect(),
                        path,
                        whole,
                        only_argument: args.len() == 1,
                        style: if parent.kind() == "perform_expr" {
                            CallStyle::Operation
                        } else if is_bus_stage(parent) {
                            CallStyle::BusStage
                        } else {
                            CallStyle::Function
                        },
                    });
                }
                // The probe is editing a callee. The enclosing argument
                // can still determine which functions are appropriate.
            }
            "fx_decl" | "send_decl" => {
                let insert = parent.kind() == "fx_decl";
                let kind = parent.child_by_field_name("kind")?;
                if node == kind {
                    return Some(name_site(if insert {
                        CallStyle::InsertName
                    } else {
                        CallStyle::SendName
                    }));
                }
                if node.kind() == "kwarg" {
                    let key = node.child_by_field_name("key")?;
                    let editing_key = key.start_byte() == offset;
                    let mut children = parent.walk();
                    return Some(CallSite {
                        name: node_text(kind, source)?.to_owned(),
                        keyword: (!editing_key)
                            .then(|| node_text(key, source).map(str::to_owned))
                            .flatten(),
                        editing_key,
                        used_keywords: parent
                            .named_children(&mut children)
                            .filter(|child| *child != node && child.kind() == "kwarg")
                            .filter_map(|child| {
                                node_text(child.child_by_field_name("key")?, source)
                                    .map(str::to_owned)
                            })
                            .collect(),
                        whole,
                        ..name_site(if insert {
                            CallStyle::Insert
                        } else {
                            CallStyle::Send
                        })
                    });
                }
            }
            "pipe_expr" if is_bus_stage(node) => {
                if node.kind() == "identifier" && node.start_byte() == offset
                    || node
                        .child_by_field_name("func")
                        .is_some_and(|callee| callee.start_byte() == offset)
                {
                    return Some(name_site(CallStyle::BusStageName));
                }
            }
            "list_expr" => path.push(ArgumentPart::List),
            "tuple_expr" => {
                let mut children = parent.walk();
                let index = parent
                    .named_children(&mut children)
                    .filter(|child| !child.is_extra())
                    .position(|child| child == node)?;
                path.push(ArgumentPart::Tuple(index));
            }
            "lambda_expr" | "value_param" | "type_expr" => return None,
            "kwarg" => {}
            _ => whole = false,
        }
        node = parent;
    }
    None
}

fn name_site(style: CallStyle) -> CallSite {
    CallSite {
        name: String::new(),
        position: 0,
        keyword: None,
        editing_key: false,
        used_keywords: Vec::new(),
        path: Vec::new(),
        whole: true,
        only_argument: true,
        style,
    }
}

fn is_bus_stage(node: Node<'_>) -> bool {
    let Some(mut pipe) = node.parent() else {
        return false;
    };
    if pipe.kind() != "pipe_expr" || pipe.child_by_field_name("right") != Some(node) {
        return false;
    }
    while let Some(parent) = pipe.parent() {
        if parent.kind() == "bus_decl" {
            return parent.child_by_field_name("projection") == Some(pipe);
        }
        if parent.kind() != "pipe_expr" || parent.child_by_field_name("left") != Some(pipe) {
            break;
        }
        pipe = parent;
    }
    false
}

fn node_text<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    source.get(node.byte_range())
}

fn open_delimiters(source: &str) -> Vec<char> {
    let mut characters = source.chars().peekable();
    let mut closers = Vec::new();
    while let Some(character) = characters.next() {
        match character {
            '\'' | '"' => {
                let mut escaped = false;
                for next in characters.by_ref() {
                    if next == '\n' || (!escaped && next == character) {
                        break;
                    }
                    escaped = !escaped && next == '\\';
                }
            }
            '#' => {
                for next in characters.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
            }
            '/' if characters.next_if_eq(&'*').is_some() => {
                while let Some(next) = characters.next() {
                    if next == '*' && characters.next_if_eq(&'/').is_some() {
                        break;
                    }
                }
            }
            '(' => closers.push(')'),
            '[' => closers.push(']'),
            '{' => closers.push('}'),
            ')' | ']' | '}' if closers.last() == Some(&character) => {
                closers.pop();
            }
            _ => {}
        }
    }
    closers
}

/// Recover the declarations the editor can read from a draft with errors.
#[must_use]
pub fn completion_program(source: &str) -> Option<Program> {
    if source.trim().is_empty() {
        return Some(Program::default());
    }
    let mut parser = Parser::new();
    parser.set_language(&neume_grammar::LANGUAGE.into()).ok()?;
    let tree = parse_tree_with_work_limit(&mut parser, source, MAX_COMPLETION_WORK).ok()?;
    Some(crate::walk::walk_complete_statements(
        &tree,
        source.as_bytes(),
    ))
}

/// Visible terminals the grammar can accept at the start of a replacement.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyntaxLookahead {
    /// The literal spelling of an accepted keyword, delimiter, or operator.
    pub literals: Vec<&'static str>,
    /// The accepted token classes, such as identifiers, numbers, and symbols.
    pub classes: Vec<&'static str>,
}

/// Ask the current grammar for continuations before the token being edited.
///
/// `start` is a UTF-8 byte offset. Callers filter by the already typed prefix
/// and supply values for open classes from the score or its registries.
#[must_use]
pub fn syntax_lookahead(source: &str, start: usize) -> SyntaxLookahead {
    let Some(before) = source.get(..start) else {
        return SyntaxLookahead::default();
    };
    let language: Language = neume_grammar::LANGUAGE.into();
    let mut parser = Parser::new();
    if parser.set_language(&language).is_err() {
        return SyntaxLookahead::default();
    }

    let state = if before.len() < source.len()
        && source[before.len()..].starts_with(|character: char| !character.is_whitespace())
    {
        state_at(&mut parser, source, start, false)
    } else {
        None
    };
    let state = state.or_else(|| {
        parser.reset();
        recovery_state(&mut parser, before)
    });
    let Some(lookahead) = state.and_then(|state| language.lookahead_iterator(state)) else {
        return SyntaxLookahead::default();
    };
    let mut literals = BTreeSet::new();
    let mut classes = BTreeSet::new();
    for symbol in lookahead.filter(|&symbol| language.node_kind_is_visible(symbol)) {
        let Some(name) = language.node_kind_for_id(symbol) else {
            continue;
        };
        if language.node_kind_is_named(symbol) {
            if matches!(
                name,
                "identifier" | "integer" | "float" | "symbol" | "pitch_atom" | "unit_suffix"
            ) {
                classes.insert(name);
            }
        } else if name == "_" || !name.starts_with('_') {
            literals.insert(name);
        }
    }
    SyntaxLookahead {
        literals: literals.into_iter().collect(),
        classes: classes.into_iter().collect(),
    }
}

fn recovery_state(parser: &mut Parser, before: &str) -> Option<u16> {
    let line = before.rsplit('\n').next().unwrap_or_default();
    if line.is_empty() {
        return Some(1);
    }
    if line.trim().is_empty() {
        // Completed probes let the external scanner emit the indent
        // without falling back to an unrelated expression recovery.
        let probes = ["\"~\"\n]\n", "_ -> 1\n", "let completion_probe = 1\n"];
        return probes
            .into_iter()
            .find_map(|probe| probe_state(parser, before, probe, true))
            .or_else(|| {
                probes
                    .into_iter()
                    .find_map(|probe| probe_state(parser, before, probe, false))
            });
    }
    prefix_state(parser, before).or_else(|| {
        ["completion_probe", "1", "\"~\""]
            .into_iter()
            .find_map(|probe| probe_state(parser, before, probe, false))
    })
}

fn state_at(parser: &mut Parser, source: &str, offset: usize, require_valid: bool) -> Option<u16> {
    let tree = parse_tree_with_work_limit(parser, source, MAX_COMPLETION_WORK).ok()?;
    let root = tree.root_node();
    if require_valid && root.has_error() {
        return None;
    }
    let node = root.descendant_for_byte_range(offset, offset + 1)?;
    start_state(node, offset)
}

fn prefix_state(parser: &mut Parser, before: &str) -> Option<u16> {
    let last_byte = before.trim_end().len().checked_sub(1)?;
    let tree = parse_tree_with_work_limit(parser, before, MAX_COMPLETION_WORK).ok()?;
    let root = tree.root_node();
    let mut node = root.descendant_for_byte_range(last_byte, last_byte + 1)?;
    let token_end = node.end_byte();
    // A completed production may be reducible even when its final leaf's
    // transition depends on lookahead. Only consider nodes ending at the
    // same token so an earlier statement cannot dominate recovery.
    loop {
        if !node.is_extra()
            && !node.is_error()
            && node.end_byte() == token_end
            && let Some(state) = valid_state(node.next_parse_state())
        {
            return Some(state);
        }
        node = node.parent()?;
    }
}

fn probe_state(parser: &mut Parser, before: &str, token: &str, require_valid: bool) -> Option<u16> {
    // A failed parse can leave resumable work inside the parser. Each probe
    // uses distinct source, so reset before giving it a fresh budget.
    parser.reset();
    let mut source = before.to_owned();
    let offset = source.len();
    source.push_str(token);
    state_at(parser, &source, offset, require_valid)
}

fn start_state(mut node: Node<'_>, offset: usize) -> Option<u16> {
    while node.start_byte() == offset {
        if !node.is_extra()
            && !node.is_error()
            && let Some(state) = valid_state(node.parse_state())
        {
            return Some(state);
        }
        node = node.parent()?;
    }
    None
}

fn valid_state(state: u16) -> Option<u16> {
    (state != 0 && state != INVALID_STATE).then_some(state)
}

#[cfg(test)]
mod tests {
    use super::syntax_lookahead;

    #[test]
    fn grammar_lookahead_follows_incomplete_declarations_and_expressions() {
        for (source, literal) in [
            ("", "@scale"),
            ("@bpm 116\n", "signature"),
            ("voice alto ", "with"),
            ("voice alto with ", "synth"),
            ("module Palette ", "extends"),
            ("macro contours ", "using"),
            ("let melody = if 1 ", "then"),
            ("let melody = ", "fn"),
            ("voice alto with synth :pluck = ", "pattern"),
            ("voice alto with synth :pluck = \"^1\" |> ", "solve"),
            ("module Palette where\n    ", "export"),
            ("let line = match choice with\n    ", "_"),
            ("let line = do\n    ", "yield"),
            ("voice x with synth :pluck = pattern [\n    ", "\""),
        ] {
            let result = syntax_lookahead(source, source.len());
            assert!(result.literals.contains(&literal), "{source:?}: {result:?}");
        }
        let source = "voice x with synth :pluck = pattern [\n    ";
        let result = syntax_lookahead(source, source.len());
        assert!(!result.literals.contains(&"if"), "{result:?}");
        let source = "voice alto with ";
        let result = syntax_lookahead(source, source.len());
        assert!(!result.literals.contains(&"@scale"));
    }
}
