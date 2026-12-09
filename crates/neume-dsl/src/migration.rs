//! Forward migration of .neu source using frozen tree-sitter parsers.

use std::{collections::BTreeSet, fmt, ops::Range, str::FromStr};

use panproto_schema::{Protocol, Schema, SchemaBuilder};
use tree_sitter::{Language, Node, Parser, Tree};

/// A grammar revision is identified by the first release to publish it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Revision {
    /// Grammar published with Neume 0.1.0.
    V0_1_0,
    /// Grammar published with Neume 0.2.0.
    V0_2_0,
    /// The grammar in this checkout, pending its first release.
    Head,
}

impl Revision {
    /// Default target for this build.
    pub const CURRENT: Self = Self::Head;

    fn language(self) -> Language {
        match self {
            Self::V0_1_0 => neume_grammar::V0_1_0.into(),
            Self::V0_2_0 => neume_grammar::V0_2_0.into(),
            Self::Head => neume_grammar::LANGUAGE.into(),
        }
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::V0_1_0 => "v0.1.0",
            Self::V0_2_0 => "v0.2.0",
            Self::Head => "HEAD",
        })
    }
}

impl FromStr for Revision {
    type Err = MigrationError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "v0.1.0" | "0.1.0" => Ok(Self::V0_1_0),
            "v0.2.0" | "0.2.0" => Ok(Self::V0_2_0),
            "HEAD" => Ok(Self::Head),
            _ => Err(MigrationError::UnknownRevision(text.to_owned())),
        }
    }
}

/// Failure to find a migration or validate one of its edits.
#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    /// Revision is absent from this build.
    #[error("unknown grammar revision `{0}` (known revisions: v0.1.0, v0.2.0, HEAD)")]
    UnknownRevision(String),
    /// This tool only migrates toward newer revisions.
    #[error("no forward migration from {from} to {to}")]
    NoPath {
        /// Source revision.
        from: Revision,
        /// Target revision.
        to: Revision,
    },
    /// The input to a revision's parser was invalid.
    #[error("{revision} syntax error near {near:?}")]
    Syntax {
        /// Revision checking this source.
        revision: Revision,
        /// Byte offset within the input to that revision.
        byte: usize,
        /// Offending node or missing token.
        near: String,
    },
    /// The bounded parser did not finish.
    #[error("could not parse with {revision}: {source}")]
    Parse {
        /// Revision checking this source.
        revision: Revision,
        /// Underlying parser error.
        source: crate::WalkError,
    },
    /// More than one contributor changed the same bytes, or an edit was invalid.
    #[error("invalid or overlapping migration edit at byte {0}")]
    Edit(usize),
    /// A released form needs a manual rewrite at a specific source position.
    #[error("{revision}: {replacement}")]
    Manual {
        /// Revision with the unsupported form.
        revision: Revision,
        /// Source location within that revision.
        byte: usize,
        /// Suggested replacement and required decision.
        replacement: String,
    },
    /// A hop did not cover all visible grammar rules removed by its target.
    #[error("{from} → {to} has no converter or manual diagnostic for {rules:?}")]
    Uncovered {
        /// Source of the hop.
        from: Revision,
        /// Target of the hop.
        to: Revision,
        /// Names of the uncovered rules.
        rules: Vec<String>,
    },
    /// Failed to construct a Panproto grammar schema.
    #[error("invalid grammar schema: {0}")]
    Schema(#[from] panproto_schema::SchemaError),
}

impl MigrationError {
    /// Offset to report against the text that produced the diagnostic, when available.
    #[must_use]
    pub const fn byte(&self) -> Option<usize> {
        match self {
            Self::Syntax { byte, .. } | Self::Manual { byte, .. } | Self::Edit(byte) => Some(*byte),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Edit {
    bytes: Range<usize>,
    replacement: String,
}

type Collector = fn(&str, Node<'_>, &mut Vec<Edit>) -> Result<(), MigrationError>;

struct Feature {
    covered: &'static [&'static str],
    collect: Collector,
}

struct Hop {
    from: Revision,
    to: Revision,
    features: &'static [Feature],
}

const HOPS: &[Hop] = &[
    Hop {
        from: Revision::V0_1_0,
        to: Revision::V0_2_0,
        // The typed score forms extend the grammar and preserve released sources.
        features: &[],
    },
    Hop {
        from: Revision::V0_2_0,
        to: Revision::Head,
        features: &[],
    },
];

/// A Panproto schema comparison for one adjacent pair.
#[derive(Debug)]
pub struct GrammarChanges {
    /// Source revision.
    pub from: Revision,
    /// Target revision.
    pub to: Revision,
    /// Visible, named node kinds added by this hop.
    pub added: Vec<String>,
    /// Visible, named node kinds removed by this hop.
    pub removed: Vec<String>,
}

/// Compare the schema of every adjacent pair and verify rule removal coverage.
pub fn check_chain() -> Result<Vec<GrammarChanges>, MigrationError> {
    HOPS.iter()
        .map(|hop| {
            let source = grammar_schema(hop.from)?;
            let target = grammar_schema(hop.to)?;
            let diff = panproto_check::diff(&source, &target);
            let uncovered: Vec<_> = diff
                .removed_vertices
                .iter()
                .filter(|rule| {
                    !hop.features
                        .iter()
                        .any(|f| f.covered.contains(&rule.as_str()))
                })
                .cloned()
                .collect();
            if !uncovered.is_empty() {
                return Err(MigrationError::Uncovered {
                    from: hop.from,
                    to: hop.to,
                    rules: uncovered,
                });
            }
            Ok(GrammarChanges {
                from: hop.from,
                to: hop.to,
                added: diff.added_vertices,
                removed: diff.removed_vertices,
            })
        })
        .collect()
}

fn grammar_schema(revision: Revision) -> Result<Schema, MigrationError> {
    let language = revision.language();
    let nodes: BTreeSet<_> = (0..language.node_kind_count())
        .filter_map(|id| u16::try_from(id).ok())
        .filter(|id| {
            *id != u16::MAX
                && language.node_kind_is_named(*id)
                && language.node_kind_is_visible(*id)
        })
        .filter_map(|id| language.node_kind_for_id(id))
        .collect();
    let protocol = Protocol {
        name: "Neume grammar rules".to_owned(),
        obj_kinds: vec!["rule".to_owned()],
        ..Protocol::default()
    };
    let mut schema = SchemaBuilder::new(&protocol).entry("source_file");
    for node in nodes {
        schema = schema.vertex(node, "rule", None)?;
    }
    Ok(schema.build()?)
}

/// Parse the input with its own grammar, compose adjacent edits, and validate
/// every intermediate output before returning the migrated text.
pub fn migrate(source: &str, from: Revision, to: Revision) -> Result<String, MigrationError> {
    let chain = HOPS
        .iter()
        .skip_while(|hop| hop.from != from)
        .take_while(|hop| hop.from != to);
    let mut revision = from;
    let mut output = source.to_owned();
    let mut tree = parse_at(&output, revision)?;
    for hop in chain {
        let mut edits = Vec::new();
        if let Some(tree) = &tree {
            for feature in hop.features {
                (feature.collect)(&output, tree.root_node(), &mut edits)?;
            }
        }
        output = apply_edits(output, edits)?;
        revision = hop.to;
        tree = parse_at(&output, revision)?;
    }
    if revision != to {
        return Err(MigrationError::NoPath { from, to });
    }
    Ok(output)
}

fn parse_at(source: &str, revision: Revision) -> Result<Option<Tree>, MigrationError> {
    if source.trim().is_empty() {
        return Ok(None);
    }
    let wrap = |source| MigrationError::Parse { revision, source };
    let mut parser = Parser::new();
    parser
        .set_language(&revision.language())
        .map_err(|_| wrap(crate::WalkError::LanguageInstall))?;
    let tree = crate::walk::parse_tree_with_budget(&mut parser, source).map_err(wrap)?;
    if let Some(node) = crate::walk::first_error(tree.root_node()) {
        let near = if node.is_missing() {
            format!("missing {}", node.kind())
        } else {
            source[node.byte_range()].chars().take(48).collect()
        };
        return Err(MigrationError::Syntax {
            revision,
            byte: node.start_byte(),
            near,
        });
    }
    Ok(Some(tree))
}

fn apply_edits(mut source: String, mut edits: Vec<Edit>) -> Result<String, MigrationError> {
    edits.sort_by_key(|edit| (edit.bytes.start, edit.bytes.end));
    let mut previous: Option<&Range<usize>> = None;
    for edit in &edits {
        if source.get(edit.bytes.clone()).is_none()
            || previous
                .is_some_and(|last| last.end > edit.bytes.start || last.start == edit.bytes.start)
        {
            return Err(MigrationError::Edit(edit.bytes.start));
        }
        previous = Some(&edit.bytes);
    }
    for edit in edits.into_iter().rev() {
        source.replace_range(edit.bytes, &edit.replacement);
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_revision_keeps_released_handler_sources_byte_for_byte() {
        for source in [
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
        ] {
            assert_eq!(
                migrate(source, Revision::V0_2_0, Revision::Head).unwrap(),
                source
            );
        }
    }

    #[test]
    fn identity_hop_preserves_bytes_parse_tree_and_checked_definitions() {
        let source = "# café\r\nsignature : Integer\r\nsignature = 3\r\neffect : Integer\r\neffect = 4\r\ncheck : Integer\r\ncheck = effect\r\nlaw = check\r\ninstance = 5\r\nwith = instance\r\nthreshold = with\r\ncompose_handlers(x: Instance) = x\r\nmask(x: Integer) = x\r\nforeign_handler(x: Integer) = x\r\nlegacy = foreign_handler(mask(compose_handlers(5)))\r\nfn(x: Integer) = x\r\nvariant = fn(signature)\r\nlet figure = match :a with\r\n    :a -> \"60\"\r\n    _ -> \"62\"\r\n";
        let migrated = migrate(source, Revision::V0_1_0, Revision::Head).unwrap();
        assert_eq!(source, migrated);
        let before = parse_at(source, Revision::V0_1_0).unwrap().unwrap();
        let after = parse_at(&migrated, Revision::Head).unwrap().unwrap();
        assert_eq!(before.root_node().to_sexp(), after.root_node().to_sexp());
        let registry = neume_package::PackageRegistry::new(
            neume_package::RegistryId::new("test.dsl.migration").unwrap(),
        )
        .snapshot();
        let checked = |tree, source: &str| {
            let ast = crate::walk(tree, source.as_bytes()).unwrap();
            crate::elaborate(&ast, &registry).unwrap().canonical()
        };
        assert_eq!(checked(&before, source), checked(&after, &migrated));
    }

    #[test]
    fn default_kit_sources_migrate_without_changing_rhythm_or_routing() {
        let source = "percussion house = kit :default\nvoice groove on house = \"bd [hh hh] sd ~\"\nvoice click with kit = \"hh ~ hh ~\"\n";
        let migrated = migrate(source, Revision::V0_2_0, Revision::Head).unwrap();
        assert_eq!(source, migrated);
        let before = parse_at(source, Revision::V0_2_0).unwrap().unwrap();
        let after = parse_at(&migrated, Revision::Head).unwrap().unwrap();
        assert_eq!(before.root_node().to_sexp(), after.root_node().to_sexp());
    }

    #[test]
    fn macro_still_names_a_bus_or_parameter_host_in_released_routes() {
        let source =
            "input knobs : midi 'Virtual'\nroute knobs -> macro\nroute knobs -> macro.'gain'\n";
        let migrated = migrate(source, Revision::V0_1_0, Revision::Head).unwrap();
        assert_eq!(source, migrated);
        let before = parse_at(source, Revision::V0_1_0).unwrap().unwrap();
        let after = parse_at(&migrated, Revision::Head).unwrap().unwrap();
        assert_eq!(before.root_node().to_sexp(), after.root_node().to_sexp());
    }

    #[test]
    fn lens_is_contextual_in_released_sources() {
        let source = "lens : Integer\nlens = 4\nview(value: Integer) = value\nstep = view(lens)\n";
        let migrated = migrate(source, Revision::V0_1_0, Revision::Head).unwrap();
        assert_eq!(source, migrated);
        let before = parse_at(source, Revision::V0_1_0).unwrap().unwrap();
        let after = parse_at(&migrated, Revision::Head).unwrap().unwrap();
        assert_eq!(before.root_node().to_sexp(), after.root_node().to_sexp());
    }

    #[test]
    fn rejects_future_syntax_in_a_released_source_and_checks_rule_inventory() {
        let source = "let figure = match 2 with\n    n if n > 1 -> \"60\"\n    _ -> \"62\"\n";
        assert!(matches!(
            migrate(source, Revision::V0_1_0, Revision::Head),
            Err(MigrationError::Syntax {
                revision: Revision::V0_1_0,
                ..
            })
        ));
        assert_eq!(
            migrate(source, Revision::Head, Revision::Head).unwrap(),
            source
        );
        let report = check_chain().unwrap();
        let release_hop = report
            .iter()
            .find(|hop| hop.from == Revision::V0_1_0 && hop.to == Revision::V0_2_0)
            .unwrap();
        for rule in [
            "match_guard",
            "hole_expr",
            "row_type",
            "module_signature",
            "module_application",
            "lambda_expr",
            "invoke_expr",
            "destructure_expr",
            "variant_type",
            "effectful_type",
            "instance_expr",
            "variant_pattern",
        ] {
            assert!(
                release_hop.added.iter().any(|added| added == rule),
                "{rule}"
            );
        }
        assert!(release_hop.removed.is_empty());
    }

    #[test]
    fn edits_are_byte_local_and_competing_edits_are_refused() {
        let edit = |bytes, replacement: &str| Edit {
            bytes,
            replacement: replacement.to_owned(),
        };
        assert_eq!(
            apply_edits("# ♫\r\na old  b".to_owned(), vec![edit(9..12, "new")]).unwrap(),
            "# ♫\r\na new  b"
        );
        assert!(matches!(
            apply_edits("abc".to_owned(), vec![edit(1..2, "x"), edit(1..1, "!")]),
            Err(MigrationError::Edit(1))
        ));
        assert!(apply_edits("é".to_owned(), vec![edit(1..2, "x")]).is_err());
    }
}
