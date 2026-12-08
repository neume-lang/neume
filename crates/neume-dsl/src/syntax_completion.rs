//! Cursor lookahead for the active .neu parser, including unfinished source.

use std::collections::BTreeSet;

use tree_sitter::{Language, Node, Parser};

use crate::walk::parse_tree_with_work_limit;

const MAX_COMPLETION_WORK: u32 = 6_000;
const INVALID_STATE: u16 = u16::MAX;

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
