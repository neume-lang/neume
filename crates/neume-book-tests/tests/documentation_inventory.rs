//! Guards for documentation inventories and architectural boundary claims.

use std::fs;
use std::path::{Path, PathBuf};

const ROOT_README: &str = include_str!("../../../README.md");
const CONTRIBUTING_POLICY: &str = include_str!("../../../CONTRIBUTING.md");
const CONDUCT_POLICY: &str = include_str!("../../../CODE_OF_CONDUCT.md");
const SECURITY_POLICY: &str = include_str!("../../../SECURITY.md");
const GOVERNANCE_POLICY: &str = include_str!("../../../GOVERNANCE.md");
const SUPPORT_POLICY: &str = include_str!("../../../SUPPORT.md");
const DEPENDENCY_POLICY: &str = include_str!("../../../DEPENDENCY_POLICY.md");
const BOOK_INDEX: &str = include_str!("../../../book/src/index.md");
const ARCHITECTURE: &str = include_str!("../../../book/src/explanation/architecture.md");
const WHY_PANPROTO: &str = include_str!("../../../book/src/explanation/why-panproto.md");
const STRUCTURAL_REFERENCE: &str = include_str!("../../../book/src/reference/structural-system.md");
const ACTIVATION_REFERENCE: &str =
    include_str!("../../../book/src/reference/package-activation.md");
const ACTIVATION_GUIDE: &str =
    include_str!("../../../book/src/how-to/verify-package-activation.md");
const ACTIVATION_EXPLANATION: &str =
    include_str!("../../../book/src/explanation/activation-contract.md");
const CRATE_MAP: &str = include_str!("../../../book/src/reference/crate-map.md");
const INSTALL_GUIDE: &str = include_str!("../../../book/src/how-to/install.md");
const UPGRADE_GUIDE: &str = include_str!("../../../book/src/how-to/upgrade-prerelease.md");
const RELEASE_ARTIFACTS: &str = include_str!("../../../book/src/reference/release-artifacts.md");
const VSCODE_INSTALL_GUIDE: &str =
    include_str!("../../../book/src/how-to/install-vscode-extension.md");
const RELEASING_GUIDE: &str = include_str!("../../../RELEASING.md");
const RELEASE_WORKFLOW: &str = include_str!("../../../.github/workflows/release.yml");
const WORKSPACE_MANIFEST: &str = include_str!("../../../Cargo.toml");
const PYTHON_METADATA: &str = include_str!("../../neume-py/pyproject.toml");
const VSCODE_METADATA: &str = include_str!("../../../editors/vscode/package.json");
const CROSS_THEORY_MATRIX: &str =
    include_str!("../../neume-cli/tests/fixtures/cross_theory_acceptance.json");
const CLI_REFERENCE: &str = include_str!("../../../book/src/reference/cli.md");
const FILE_FORMAT_REFERENCE: &str = include_str!("../../../book/src/reference/file-formats.md");
const RENDER_GUIDE: &str = include_str!("../../../book/src/how-to/render-to-files.md");
const MICROHOUSE_PERFORMING: &str =
    include_str!("../../../book/src/tutorials/03-microhouse/07-performing.md");
const OUTPUT_README: &str = include_str!("../../neume-output/README.md");
const CLI_EXPORT_SOURCE: &str = include_str!("../../neume-cli/src/export.rs");
const MIDI_OUTPUT_SOURCE: &str = include_str!("../../neume-output/src/midi.rs");
const MPE_OUTPUT_SOURCE: &str = include_str!("../../neume-output/src/mpe.rs");
const MUSICXML_OUTPUT_SOURCE: &str = include_str!("../../neume-output/src/musicxml.rs");
const RPP_OUTPUT_SOURCE: &str = include_str!("../../neume-output/src/rpp.rs");
const LILYPOND_SCORE_ROUTE_SOURCE: &str =
    include_str!("../../neume-foreign/src/routes/lilypond_score.rs");
const FOREIGN_SCORE_ROUTE_TESTS: &str =
    include_str!("../../neume-foreign/tests/score_route_lilypond_abc.rs");

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("book-test crate is nested directly under the workspace")
        .to_owned()
}

fn workspace_crates() -> Vec<(String, PathBuf)> {
    let mut crates = fs::read_dir(workspace_root().join("crates"))
        .expect("crate directory is readable")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("Cargo.toml").is_file())
        .filter_map(|path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)?;
            Some((name, path))
        })
        .collect::<Vec<_>>();
    crates.sort_by(|left, right| left.0.cmp(&right.0));
    crates
}

fn collect_authored_markdown(root: &Path, path: &Path, files: &mut Vec<PathBuf>) {
    if path == root.join(".git")
        || path == root.join("target")
        || path == root.join("book/book")
        || path == root.join("notes")
        || path == root.join("plans")
        || path
            .file_name()
            .is_some_and(|name| name == "node_modules" || name == ".venv")
    {
        return;
    }

    if path.is_dir() {
        for entry in fs::read_dir(path)
            .unwrap_or_else(|error| panic!("{} is unreadable: {error}", path.display()))
        {
            let entry = entry.unwrap_or_else(|error| {
                panic!("an entry under {} is unreadable: {error}", path.display())
            });
            collect_authored_markdown(root, &entry.path(), files);
        }
    } else if path.extension().is_some_and(|extension| extension == "md") {
        files.push(path.to_owned());
    }
}

fn reader_markdown_files() -> Vec<PathBuf> {
    let root = workspace_root();
    let mut files = vec![root.join("README.md")];
    collect_authored_markdown(&root, &root.join("book/src"), &mut files);
    files.sort();
    files
}

fn contains_numeric_claim(source: &str, claim: &str) -> bool {
    let mut offset = 0;
    while let Some(relative) = source[offset..].find(claim) {
        let start = offset + relative;
        let has_numeric_prefix = source[..start]
            .chars()
            .next_back()
            .is_some_and(|character| character.is_ascii_digit());
        if !has_numeric_prefix {
            return true;
        }
        offset = start + claim.len();
    }
    false
}

#[test]
fn authored_markdown_avoids_em_and_en_dashes() {
    let root = workspace_root();
    let mut files = Vec::new();
    collect_authored_markdown(&root, &root, &mut files);
    files.sort();

    assert!(!files.is_empty(), "workspace Markdown inventory is empty");
    for path in files {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{} is unreadable: {error}", path.display()));
        for (line_index, line) in source.lines().enumerate() {
            assert!(
                !line.contains('\u{2013}') && !line.contains('\u{2014}'),
                "{}:{} contains a prohibited en dash or em dash",
                path.display(),
                line_index + 1
            );
        }
    }
}

#[test]
fn governance_policy_entry_points_cover_the_repository_contract() {
    for destination in [
        "CODE_OF_CONDUCT.md",
        "SECURITY.md",
        "GOVERNANCE.md",
        "SUPPORT.md",
        "DEPENDENCY_POLICY.md",
        "RELEASING.md",
    ] {
        assert!(
            ROOT_README.contains(&format!("]({destination})")),
            "root README omits policy entry point `{destination}`"
        );
    }

    for destination in [
        "CODE_OF_CONDUCT.md",
        "SECURITY.md",
        "GOVERNANCE.md",
        "SUPPORT.md",
    ] {
        assert!(
            CONTRIBUTING_POLICY.contains(&format!("]({destination})")),
            "contributor entry point omits `{destination}`"
        );
    }

    for marker in [
        "GitHub Security Advisory",
        "[NEUME SECURITY]",
        "Three calendar days",
        "Seven calendar days",
        "Every fourteen calendar days",
        "## Exercising the reporting process",
        "](release/readiness/README.md)",
    ] {
        assert!(
            SECURITY_POLICY.contains(marker),
            "security policy omits required marker `{marker}`"
        );
    }
    for marker in [
        "### Contributor",
        "### Reviewer",
        "### Maintainer",
        "## Decision process",
        "## Appeals",
        "## Merge and release authority",
        "## Inactivity and succession",
        "## Exercising the decision process",
        "](release/readiness/README.md)",
    ] {
        assert!(
            GOVERNANCE_POLICY.contains(marker),
            "governance policy omits required marker `{marker}`"
        );
    }
    assert!(
        CONDUCT_POLICY.contains("Confidential reporting")
            && CONDUCT_POLICY.contains("Conflicts and appeals"),
        "conduct policy must retain confidential reporting and appeal paths"
    );
    assert!(
        SUPPORT_POLICY.contains("## Support boundaries")
            && SUPPORT_POLICY.contains("## Response expectations"),
        "support policy must retain response expectations and boundaries"
    );
    assert!(
        DEPENDENCY_POLICY.contains("](GOVERNANCE.md)")
            && DEPENDENCY_POLICY.contains("](SECURITY.md)"),
        "dependency exceptions must link governance and private security paths"
    );
    for destination in [
        "GOVERNANCE.md",
        "SECURITY.md",
        "SUPPORT.md",
        "CODE_OF_CONDUCT.md",
    ] {
        assert!(
            RELEASING_GUIDE.contains(&format!("]({destination})")),
            "release entry point omits `{destination}`"
        );
    }
}

#[test]
fn root_readme_links_to_a_complete_workspace_crate_map() {
    assert!(ROOT_README.contains("](https://neumelang.org/book/reference/crate-map.html)"));
    for (crate_name, _) in workspace_crates() {
        let marker = format!(
            "| [`{crate_name}`](https://github.com/neume-lang/neume/tree/main/crates/{crate_name})"
        );
        assert!(
            CRATE_MAP.contains(&marker),
            "crate map omits workspace crate `{crate_name}`"
        );
    }
}

#[test]
fn architecture_links_to_the_authoritative_crate_and_activation_references() {
    for path in [
        "../reference/crate-map.md",
        "../reference/package-activation.md",
    ] {
        assert!(
            ARCHITECTURE.contains(&format!("]({path})")),
            "architecture must link to `{path}`"
        );
    }
}

#[test]
fn activation_docs_match_the_executable_matrix() {
    let matrix: serde_json::Value =
        serde_json::from_str(CROSS_THEORY_MATRIX).expect("cross-theory matrix remains valid JSON");
    let surfaces = matrix["surfaces"]
        .as_array()
        .expect("matrix surfaces remain an array");
    let fixtures = matrix["fixtures"]
        .as_array()
        .expect("matrix fixtures remain an array");

    let supported = fixtures
        .iter()
        .flat_map(|fixture| {
            fixture["cells"]
                .as_array()
                .expect("fixture cells remain an array")
        })
        .filter(|cell| cell["status"].as_str() == Some("supported"))
        .count();
    let total = surfaces.len() * fixtures.len();

    for surface in surfaces {
        let name = surface
            .as_str()
            .expect("matrix surface names remain strings");
        assert!(
            ACTIVATION_REFERENCE.contains(&format!("| `{name}` |")),
            "activation reference omits surface `{name}`"
        );
    }
    for fixture in fixtures {
        let id = fixture["id"]
            .as_str()
            .expect("matrix fixture identifiers remain strings");
        assert!(
            ACTIVATION_REFERENCE.contains(&format!("| `{id}` |")),
            "activation reference omits fixture `{id}`"
        );
    }

    let claim = format!(
        "{supported} supported cells and {} unsupported cells out of {total}",
        total - supported
    );
    for (name, document) in [
        ("reference", ACTIVATION_REFERENCE),
        ("how-to", ACTIVATION_GUIDE),
        ("explanation", ACTIVATION_EXPLANATION),
    ] {
        let normalized = document.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            normalized.contains(&claim),
            "activation {name} must derive its coverage claim from the matrix"
        );
    }
}

#[test]
fn export_capability_inventory_links_documentation_to_executable_owners() {
    struct Capability<'a> {
        claim: &'a str,
        command: &'a str,
        api: &'a str,
        test: &'a str,
        implementation: &'a str,
        tests: &'a str,
    }

    let capabilities = [
        Capability {
            claim: "Multi-voice MIDI is Type 1 with one track per voice",
            command: "neume export -f midi",
            api: "write_multi_voice_midi",
            test: "export_neu_multi_voice_midi_writes_type1_track_per_voice",
            implementation: MIDI_OUTPUT_SOURCE,
            tests: CLI_EXPORT_SOURCE,
        },
        Capability {
            claim: "MPE combines scheduled notes in one Type 0 MPE track",
            command: "neume export -f mpe",
            api: "write_mpe_with_metadata",
            test: "export_named_tuning_as_mpe_emits_nonzero_per_note_bend",
            implementation: MPE_OUTPUT_SOURCE,
            tests: CLI_EXPORT_SOURCE,
        },
        Capability {
            claim: "Multi-voice MusicXML has one part per voice",
            command: "neume export -f musicxml",
            api: "write_multi_voice_musicxml",
            test: "export_neu_multi_voice_musicxml_writes_part_per_voice",
            implementation: MUSICXML_OUTPUT_SOURCE,
            tests: CLI_EXPORT_SOURCE,
        },
        Capability {
            claim: "Reaper export has one track per voice",
            command: "neume export -f rpp",
            api: "write_rpp",
            test: "export_neu_multi_voice_rpp_writes_track_per_voice",
            implementation: RPP_OUTPUT_SOURCE,
            tests: CLI_EXPORT_SOURCE,
        },
        Capability {
            claim: "CLI Lilypond needs a selected voice for multi-voice input",
            command: "neume export -f lilypond --track-name VOICE",
            api: "pattern_to_lilypond",
            test: "export_neu_multi_voice_lilypond_requires_track_name",
            implementation: CLI_EXPORT_SOURCE,
            tests: CLI_EXPORT_SOURCE,
        },
        Capability {
            claim: "The semantic LilyPond score route preserves multiple voice blocks",
            command: "neume convert --from lilypond --to musicxml --capability score",
            api: "LilypondScoreCodec",
            test: "lilypond_parallel_music_preserves_real_polyphony",
            implementation: LILYPOND_SCORE_ROUTE_SOURCE,
            tests: FOREIGN_SCORE_ROUTE_TESTS,
        },
    ];

    for capability in capabilities {
        for evidence in [
            capability.claim,
            capability.command,
            capability.api,
            capability.test,
        ] {
            assert!(
                FILE_FORMAT_REFERENCE.contains(evidence),
                "file-format capability inventory omits `{evidence}`"
            );
        }
        assert!(
            capability
                .implementation
                .contains(capability.api.split("::").last().unwrap()),
            "documented API `{}` is absent from its implementation owner",
            capability.api
        );
        assert!(
            capability.tests.contains(capability.test),
            "documented executable evidence `{}` is absent",
            capability.test
        );
    }

    let multi_voice_dispatch = CLI_EXPORT_SOURCE
        .split("fn emit_multi(")
        .nth(1)
        .and_then(|source| source.split("fn scaled_cycle(").next())
        .expect("multi-voice export dispatch remains identifiable");
    assert!(
        multi_voice_dispatch.contains("let degree_events = voices.iter().flat_map"),
        "MPE documentation requires one combined degree-event stream"
    );
    assert_eq!(
        multi_voice_dispatch
            .matches("write_mpe_with_metadata(")
            .count(),
        1,
        "multi-voice MPE dispatch must use one writer call"
    );
    assert!(
        MPE_OUTPUT_SOURCE.contains("Header::new(Format::SingleTrack"),
        "MPE documentation requires the writer's Type 0 single-track header"
    );

    for document in [CLI_REFERENCE, FILE_FORMAT_REFERENCE, RENDER_GUIDE] {
        for target in ["midi", "mpe", "musicxml", "rpp", "lilypond"] {
            assert!(
                document.contains(target),
                "target-specific export documentation omits `{target}`"
            );
        }
    }

    for document in [
        CLI_REFERENCE,
        FILE_FORMAT_REFERENCE,
        RENDER_GUIDE,
        MICROHOUSE_PERFORMING,
    ] {
        assert!(
            document.contains("--track-name"),
            "export documentation must explain the voice-selection boundary"
        );
    }

    for stale_claim in [
        "Each invocation exports exactly one voice",
        "The `neume export` CLI always calls the single-part",
        "Velocity becomes `<dynamics>`",
        "`--title`, `--composer` flags",
        "Lilypond exports a partwise score",
    ] {
        assert!(
            !CLI_REFERENCE.contains(stale_claim)
                && !FILE_FORMAT_REFERENCE.contains(stale_claim)
                && !RENDER_GUIDE.contains(stale_claim)
                && !MICROHOUSE_PERFORMING.contains(stale_claim)
                && !OUTPUT_README.contains(stale_claim),
            "public export documentation repeats stale claim `{stale_claim}`"
        );
    }

    for evidence in [
        "multi_tempo_timeline_emits_a_meta_per_point",
        "meter_metadata_emits_matching_time_signature",
        "composer_and_album_emit_copyright_meta_at_tick_zero",
    ] {
        assert!(
            MIDI_OUTPUT_SOURCE.contains(evidence),
            "MIDI metadata claim lacks executable evidence `{evidence}`"
        );
    }
    assert!(
        MUSICXML_OUTPUT_SOURCE.contains("six_eight_meter_emits_matching_time_signature")
            && MUSICXML_OUTPUT_SOURCE.contains("Slurs, dynamics, articulations"),
        "MusicXML meter and omission claims must remain source-backed"
    );
    assert!(
        RPP_OUTPUT_SOURCE.contains("Device chains, automation, and routing are out of scope"),
        "Reaper limitation claim must remain source-backed"
    );
}

#[test]
fn reader_docs_reject_stale_workspace_counts() {
    let crate_count = workspace_crates().len();
    for path in reader_markdown_files() {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{} is unreadable: {error}", path.display()));
        for stale_count in 1..100 {
            if stale_count == crate_count {
                continue;
            }
            for stale_claim in [
                format!("{stale_count} workspace crates"),
                format!("{stale_count}-crate workspace"),
                format!("{stale_count}-crate prerelease workspace"),
            ] {
                assert!(
                    !contains_numeric_claim(&source, &stale_claim),
                    "{} contains stale architecture count `{stale_claim}`",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn crate_readmes_name_the_package_and_point_to_usage() {
    for (crate_name, crate_path) in workspace_crates() {
        let readme_path = crate_path.join("README.md");
        let readme = fs::read_to_string(&readme_path)
            .unwrap_or_else(|error| panic!("{} is unreadable: {error}", readme_path.display()));
        assert!(
            readme.starts_with(&format!("# {crate_name}\n")),
            "{} must begin with its package name",
            readme_path.display()
        );
        assert!(
            readme.lines().any(|line| {
                line.contains("](") && !line.to_ascii_lowercase().contains("license")
            }),
            "{} must link to the crate's source, examples, or documentation",
            readme_path.display()
        );
        assert!(
            readme.to_ascii_lowercase().contains("[mit license]("),
            "{} must link to the MIT license",
            readme_path.display()
        );
    }
}

#[test]
fn repository_documentation_local_links_resolve() {
    let root = workspace_root();
    let mut markdown = vec![
        root.join("README.md"),
        root.join("CONTRIBUTING.md"),
        root.join("RELEASING.md"),
    ];
    markdown.extend(
        workspace_crates()
            .into_iter()
            .map(|(_, crate_path)| crate_path.join("README.md")),
    );
    collect_authored_markdown(&root, &root.join("docs"), &mut markdown);

    for document_path in markdown {
        let document = fs::read_to_string(&document_path)
            .unwrap_or_else(|error| panic!("{} is unreadable: {error}", document_path.display()));
        let mut remainder = document.as_str();
        while let Some(link_start) = remainder.find("](") {
            remainder = &remainder[link_start + 2..];
            let Some(link_end) = remainder.find(')') else {
                panic!("{} contains an unterminated link", document_path.display());
            };
            let destination = &remainder[..link_end];
            remainder = &remainder[link_end + 1..];
            if destination.starts_with("http://")
                || destination.starts_with("https://")
                || destination.starts_with("mailto:")
            {
                continue;
            }
            let destination = destination
                .strip_prefix('<')
                .and_then(|value| value.strip_suffix('>'))
                .unwrap_or(destination);
            let path = destination
                .split_once('#')
                .map_or(destination, |(path, _)| path);
            if path.is_empty() {
                continue;
            }
            let resolved = document_path
                .parent()
                .expect("Markdown document has a parent directory")
                .join(path);
            assert!(
                resolved.exists(),
                "{} links to missing local path `{destination}`",
                document_path.display()
            );
        }
    }
}

#[test]
fn documented_neume_example_paths_exist() {
    let root = workspace_root();
    let mut checked = 0;
    for path in reader_markdown_files() {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{} is unreadable: {error}", path.display()));
        let mut remainder = source.as_str();
        while let Some(start) = remainder.find("examples/") {
            remainder = &remainder[start..];
            let end = remainder
                .find(|character: char| {
                    !character.is_ascii_alphanumeric()
                        && !matches!(character, '/' | '.' | '_' | '-')
                })
                .unwrap_or(remainder.len());
            let example = &remainder[..end];
            remainder = &remainder[end..];
            if !std::path::Path::new(example)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("neu"))
                || example.starts_with("examples/work/")
            {
                continue;
            }
            checked += 1;
            assert!(
                root.join(example).is_file(),
                "{} references missing Neume example `{example}`",
                path.display()
            );
        }
    }
    assert!(
        checked >= 100,
        "example inventory unexpectedly small: checked {checked} references"
    );
}

#[test]
fn documented_cargo_package_commands_name_workspace_crates() {
    let crates = workspace_crates()
        .into_iter()
        .map(|(name, _)| name)
        .collect::<std::collections::BTreeSet<_>>();
    let mut checked = std::collections::BTreeSet::new();
    let commands = [
        "cargo run ",
        "cargo build ",
        "cargo test ",
        "cargo check ",
        "cargo clippy ",
        "cargo doc ",
    ];
    for path in reader_markdown_files() {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{} is unreadable: {error}", path.display()));
        for line in source
            .lines()
            .filter(|line| commands.iter().any(|command| line.contains(command)))
        {
            let words = line.split_ascii_whitespace().collect::<Vec<_>>();
            for package in words
                .windows(2)
                .filter(|pair| pair[0] == "-p" || pair[0] == "--package")
                .map(|pair| pair[1].trim_end_matches(['\\', '`', '.', ',', ')']))
            {
                checked.insert(package.to_owned());
                assert!(
                    crates.contains(package),
                    "{} names unknown workspace package `{package}` in `{line}`",
                    path.display()
                );
            }
        }
    }
    for package in ["neume-cli", "neume-tui", "neume-atproto"] {
        assert!(checked.contains(package), "missing a command for {package}");
    }
}

#[test]
fn every_distribution_surface_declares_mit_and_prerelease_status() {
    let root = workspace_root();
    let license = fs::read_to_string(root.join("LICENSE")).expect("LICENSE is readable");
    assert!(
        license.starts_with("MIT License\n\nCopyright (c)"),
        "LICENSE must contain the MIT license text and copyright notice"
    );
    assert!(
        WORKSPACE_MANIFEST.contains("license      = \"MIT\""),
        "Rust workspace metadata must declare MIT"
    );
    for (crate_name, crate_path) in workspace_crates() {
        let manifest_path = crate_path.join("Cargo.toml");
        let manifest = fs::read_to_string(&manifest_path)
            .unwrap_or_else(|error| panic!("{} is unreadable: {error}", manifest_path.display()));
        let has_mit_license = manifest.lines().any(|line| {
            let line = line.trim();
            line.starts_with("license") && (line.contains("workspace") || line.contains("\"MIT\""))
        });
        assert!(
            has_mit_license,
            "{crate_name} must inherit or declare the workspace MIT license"
        );
    }
    assert!(
        PYTHON_METADATA.contains("license = \"MIT\"")
            && PYTHON_METADATA.contains("Development Status :: 2 - Pre-Alpha"),
        "Python metadata must declare MIT and prerelease status"
    );
    assert!(
        VSCODE_METADATA.contains("\"license\": \"MIT\"")
            && VSCODE_METADATA.contains("\"preview\": true"),
        "VS Code metadata must declare MIT and preview status"
    );
    assert!(
        ROOT_README.contains("[MIT License](LICENSE)")
            && ROOT_README.contains("Neume is prerelease software."),
        "root README must declare MIT and prerelease status"
    );
    assert!(
        BOOK_INDEX.contains("[MIT License]")
            && BOOK_INDEX.contains("Neume is prerelease software."),
        "book index must declare MIT and prerelease status"
    );
    for stale_license_claim in ["MIT / Apache-2.0", "MIT OR Apache-2.0"] {
        assert!(
            !ROOT_README.contains(stale_license_claim) && !BOOK_INDEX.contains(stale_license_claim),
            "reader documentation repeats stale license claim `{stale_license_claim}`"
        );
    }
}

#[test]
fn current_docs_state_the_actual_panproto_boundary() {
    for (path, source) in [
        (
            "book/src/reference/structural-system.md",
            STRUCTURAL_REFERENCE,
        ),
        ("book/src/reference/crate-map.md", CRATE_MAP),
    ] {
        for stale_claim in [
            "owns all Panproto dependencies",
            "Every semantic bridge into Panproto",
        ] {
            assert!(
                !source.contains(stale_claim),
                "{path} repeats stale ownership claim `{stale_claim}`"
            );
        }
    }

    assert!(
        STRUCTURAL_REFERENCE.contains("single interchange boundary for identities"),
        "structural reference must state the scope of neume-panproto ownership"
    );
    assert!(
        CRATE_MAP.contains("Purpose-specific core schemas"),
        "crate map must name the purpose-specific Panproto integrations"
    );
}

#[test]
fn current_panproto_pin_is_single_source_and_documented() {
    let tags = WORKSPACE_MANIFEST
        .lines()
        .filter(|line| line.trim_start().starts_with("panproto-"))
        .map(|line| {
            let tag = line
                .split("tag = \"")
                .nth(1)
                .and_then(|suffix| suffix.split('"').next())
                .expect("every Panproto workspace dependency has a Git tag");
            tag.to_owned()
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        tags.len(),
        1,
        "all Panproto crates must share one upstream tag"
    );
    let tag = tags.iter().next().expect("Panproto dependency inventory");
    for (path, source) in [
        ("book/src/explanation/architecture.md", ARCHITECTURE),
        ("book/src/explanation/why-panproto.md", WHY_PANPROTO),
    ] {
        assert!(
            source.contains(tag),
            "{path} must state current Panproto pin {tag}"
        );
    }
}

#[test]
fn install_guide_does_not_pin_a_transitive_crate_count() {
    assert!(
        !INSTALL_GUIDE.contains("eighteen panproto crates"),
        "install guide carries a stale transitive dependency count"
    );
    assert!(
        INSTALL_GUIDE.contains("current feature graph"),
        "install guide should direct readers to the current feature graph"
    );
}

#[test]
fn release_documentation_matches_distribution_metadata_and_workflow() {
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    ] {
        assert!(
            RELEASE_WORKFLOW.contains(target),
            "release workflow omits native target {target}"
        );
        assert!(
            RELEASE_ARTIFACTS.contains(target),
            "release artifact reference omits native target {target}"
        );
    }

    for target in ["linux-x64", "darwin-x64", "darwin-arm64", "win32-x64"] {
        assert!(
            RELEASE_WORKFLOW.contains(&format!("vsce_target: {target}")),
            "release workflow omits VS Code target {target}"
        );
        assert!(
            VSCODE_INSTALL_GUIDE.contains(&format!("`{target}`")),
            "VS Code installation guide omits target {target}"
        );
    }

    let vscode: serde_json::Value =
        serde_json::from_str(VSCODE_METADATA).expect("VS Code metadata remains valid JSON");
    let vscode_engine = vscode["engines"]["vscode"]
        .as_str()
        .expect("VS Code engine remains a string");
    assert_eq!(vscode_engine, "^1.91.0");
    assert!(
        VSCODE_INSTALL_GUIDE.contains("VS Code 1.91 or newer"),
        "VS Code guide must state the metadata's minimum editor version"
    );

    assert!(
        PYTHON_METADATA.contains("requires-python = \">=3.10\""),
        "Python metadata must retain the documented minimum"
    );
    for version in ["3.10", "3.14"] {
        assert!(
            RELEASE_WORKFLOW.contains(&format!("python: \"{version}\"")),
            "release workflow omits Python {version} installed-wheel tests"
        );
        assert!(
            RELEASE_ARTIFACTS.contains(&format!("Python {version}")),
            "release reference omits Python {version} test evidence"
        );
    }

    for crate_name in [
        "neume-core",
        "neume-cat",
        "neume-hierarchy",
        "neume-bus",
        "neume-package",
    ] {
        assert!(
            RELEASE_ARTIFACTS.contains(&format!("`{crate_name}`")),
            "release reference omits public crate {crate_name}"
        );
    }

    for (source, install_path) in [
        (
            ROOT_README,
            "https://neumelang.org/book/how-to/install.html",
        ),
        (RELEASE_ARTIFACTS, "../how-to/install.md"),
    ] {
        assert!(
            source.contains(&format!("]({install_path})")),
            "distribution overview must link to its installation instructions"
        );
    }
    assert!(
        RELEASE_WORKFLOW.contains("xargs -0 sha256sum")
            && INSTALL_GUIDE.contains("SHA256SUMS")
            && UPGRADE_GUIDE.contains("SHA256SUMS"),
        "release workflow and user guides must share the checksum contract"
    );
    assert!(
        RELEASING_GUIDE.contains("four inspected, target-specific VSIX files"),
        "maintainer guide must describe all four extension artifacts"
    );
    assert!(
        UPGRADE_GUIDE
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .contains("can change between prereleases"),
        "upgrade guide must state the clean prerelease contract"
    );
}
