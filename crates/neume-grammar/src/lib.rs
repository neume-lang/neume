//! Tree-sitter grammar for the neume DSL.
//!
//! The crate ships a generated `parser.c`, a `build.rs` that compiles
//! it via the `cc` crate, and a single Rust entry point: [`LANGUAGE`],
//! which exposes the C parser as a `tree_sitter_language::LanguageFn`.
//! Consumers convert it to `tree_sitter::Language` via the standard
//! `From` impls in the `tree-sitter` crate.
//!
//! The grammar source lives at the workspace root in `grammar.js` and
//! is regenerated with `tree-sitter generate`. The generated `parser.c`
//! is checked in so this crate builds without the `tree-sitter` CLI.

#![doc(html_root_url = "https://docs.rs/neume-grammar/0.3.0")]
// The FFI binding to the tree-sitter C parser is the one place in the
// neume Rust workspace that legitimately needs unsafe code. The
// surface is a single function pointer hand-off; we contain the
// allowance here rather than relaxing it workspace-wide.
#![allow(unsafe_code)]

use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn tree_sitter_neume() -> *const ();
}

/// The neume DSL tree-sitter language, ready to be installed on a
/// `tree_sitter::Parser`.
///
/// # Example
///
/// ```no_run
/// use tree_sitter::Parser;
///
/// let mut parser = Parser::new();
/// parser
///     .set_language(&neume_grammar::LANGUAGE.into())
///     .expect("install neume language");
/// let tree = parser.parse("composition main { }", None).unwrap();
/// assert!(!tree.root_node().has_error());
/// ```
pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_neume) };

#[cfg(all(feature = "migration", not(target_family = "wasm")))]
unsafe extern "C" {
    fn tree_sitter_neume_v0_1_0() -> *const ();
    fn tree_sitter_neume_v0_2_0() -> *const ();
}

/// Frozen parser for `.neu` source from the 0.1.0 release.
#[cfg(all(feature = "migration", not(target_family = "wasm")))]
pub const V0_1_0: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_neume_v0_1_0) };

/// Frozen parser for `.neu` source from the 0.2.0 release.
#[cfg(all(feature = "migration", not(target_family = "wasm")))]
pub const V0_2_0: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_neume_v0_2_0) };

/// Tree-sitter highlight queries shipped alongside the grammar.
///
/// Loaded eagerly at compile time so consumers do not need a working
/// directory to consult the file system.
pub const HIGHLIGHTS_QUERY: &str = include_str!("../queries/highlights.scm");

#[cfg(test)]
mod tests {
    use super::*;

    fn parser() -> tree_sitter::Parser {
        let mut p = tree_sitter::Parser::new();
        p.set_language(&LANGUAGE.into()).unwrap();
        p
    }

    fn parse_with_watchdog(p: &mut tree_sitter::Parser, src: &str) -> Option<tree_sitter::Tree> {
        let bytes = src.as_bytes();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        let mut watchdog = move |_s: &tree_sitter::ParseState| -> std::ops::ControlFlow<()> {
            if std::time::Instant::now() >= deadline {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        };
        let opts = tree_sitter::ParseOptions::new().progress_callback(&mut watchdog);
        p.parse_with_options(&mut |off, _pos| &bytes[off..], None, Some(opts))
    }

    #[test]
    fn minimal_source_parses_without_error() {
        // The grammar's `source_file` is `seq(repeat($._newline),
        // repeat($._statement))`; a single `@bpm` directive is the
        // smallest input that exercises both repeats and the external
        // indent-aware scanner end-to-end. Buffers that contain only
        // whitespace / newlines hit a known interaction between
        // tree-sitter's recovery mode and the scanner; the parsing
        // path in the live editor handles that via early-returns in
        // the highlight and walk paths.
        let mut p = parser();
        let tree = parse_with_watchdog(&mut p, "@bpm 120\n")
            .expect("minimal parse should not be cancelled");
        assert!(
            !tree.root_node().has_error(),
            "minimal source must be a valid program"
        );
    }

    #[test]
    fn windows_line_endings_preserve_indentation_and_pipe_continuations() {
        let source = concat!(
            "# Native rehearsal\n",
            "@bpm 120\n\n",
            "@on_load\n",
            "    # The body belongs to the hook.\n",
            "    let initial = true\n",
            "\n",
            "voice melody on default = \"60 62\"\n",
            "    |> transpose(2)\n",
        );
        let windows_source = source.replace('\n', "\r\n");
        let mut parser = parser();
        let lf = parse_with_watchdog(&mut parser, source).expect("parse LF source");
        let crlf = parse_with_watchdog(&mut parser, &windows_source).expect("parse CRLF source");
        assert!(!lf.root_node().has_error(), "{:?}", lf.root_node());
        assert!(!crlf.root_node().has_error(), "{:?}", crlf.root_node());
        assert_eq!(lf.root_node().to_sexp(), crlf.root_node().to_sexp());
    }

    #[test]
    fn highlights_query_is_present() {
        assert!(HIGHLIGHTS_QUERY.contains('@') || !HIGHLIGHTS_QUERY.is_empty());
    }

    #[test]
    fn sieve_island_does_not_conflict_with_pattern_operators() {
        let mut parser = parser();
        for source in [
            "let s = sieve (3@0 | 4@1) & ~(12@5)\n",
            "voice drums on kit = rhythm sieve (3@0 | 4@1) on 1/16\n",
            "voice a on synth = \"60\" |> transpose(2) || \"64\"\n",
        ] {
            let tree = parse_with_watchdog(&mut parser, source).expect("parse completes");
            assert!(
                !tree.root_node().has_error(),
                "unexpected conflict for `{source}`: {}",
                tree.root_node().to_sexp()
            );
        }
    }

    #[test]
    fn removed_plr_walk_surface_is_a_syntax_error() {
        let mut parser = parser();
        let source =
            "voice pads on synth = walk pads over :plr from 'C' step { P:1 } every 1 bar\n";
        let tree = parse_with_watchdog(&mut parser, source).expect("recovery parse completes");
        assert!(
            tree.root_node().has_error(),
            "the unreleased PLR island must not remain accepted: {}",
            tree.root_node().to_sexp()
        );
    }
}
