//! Regression-pin: every `.neu` file shipped under `examples/small/`,
//! `examples/compositions/`, `examples/smoke/`, and `examples/golden/`
//! (recursively) parses, schedules, and denotes without errors.
//!
//! Catches "example drifted past the DSL" failures (recipe-name
//! renames, transform signature changes, removed grammar productions)
//! that pure unit tests miss because they don't exercise the real
//! example file set users hit first.

use std::path::PathBuf;

use neume_dsl::{ScheduleError, denote::denote, schedule::schedule, walk::parse};

/// Path suffixes of examples that legitimately fail to schedule.
/// Each entry must return `Err` from `schedule` (never panic); the
/// schedule test asserts `Err` for these and `Ok` for everything else.
/// These are single-feature grammar demonstrations under
/// `examples/small/expressions` (plus the full-surface smoke fixture):
/// they exist to pin the syntax of an expression form, and the schedule
/// evaluator accepts only a subset of expression forms as playable voice
/// bodies. A file leaving this list (starting to schedule cleanly) fails
/// the test as a stale entry, so the allowlist cannot silently rot.
const EXPECT_SCHEDULE_ERR: &[&str] = &[
    // Uses tonal package constructors and therefore requires the production
    // application composition root. `neume-cli` owns the end-to-end
    // realization/scheduling tests for this score; the package-neutral DSL
    // scheduler must return a typed missing-binding error here.
    "examples/compositions/microhouse_d_dorian.neu",
    // Voice body is an `at` region-selector expression, not a playable
    // voice body form.
    "examples/small/expressions/at_selector.neu",
    // Top-level `let` bound to a `do` block; the schedule evaluator does
    // not resolve `do`-local bindings, so `yield base` is an unknown
    // binding.
    "examples/small/expressions/do_block.neu",
    // Voice body is `cycle [ ... ]` over a list literal, which the
    // schedule evaluator does not accept as a playable voice body.
    "examples/small/expressions/loop_cycle_exprs.neu",
    // Voice body is a `quote <name> into <transform>` expression, not a
    // playable voice body form.
    "examples/small/expressions/quote_into.neu",
    // Top-level `let` bindings of tuple and list literals with no playable
    // voice or section.
    "examples/small/expressions/tuples_lists.neu",
    // `on cue` action references `crossfade`, which is not a schedulable
    // pattern function; the file demonstrates cue and on-cue syntax.
    "examples/small/structure/cue_demo.neu",
    // Declares `module GrooveBox(seed : Int = 7)`; a parametric module
    // cannot be lifted into the host scope without dropping its
    // parameters, so the schedule layer rejects it with a typed error.
    "examples/small/structure/module_decl.neu",
    // Comprehensive grammar-surface fixture; the schedule evaluator does
    // not resolve the `humanize` transform constructor called in a `let`
    // binding position.
    "examples/smoke/full_surface.neu",
];

// These scores prepare through the standard application, which supplies
// the provider. The package-neutral scheduler must report the missing key.
const REQUIRES_STANDARD_PROVIDER: &[&str] = &[
    "examples/small/effects/foreign_delay.neu",
    "examples/small/effects/law_checked_delay.neu",
    "examples/small/performance/two_knob_phrases.neu",
];

fn workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .expect("crates parent")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn examples() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut roots = vec![
        workspace_root().join("examples/small"),
        workspace_root().join("examples/compositions"),
        workspace_root().join("examples/smoke"),
        workspace_root().join("examples/golden"),
    ];
    while let Some(root) = roots.pop() {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                roots.push(path);
                continue;
            }
            if path.extension().and_then(|s| s.to_str()) == Some("neu") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn every_example_parses_clean() {
    let mut failed: Vec<(PathBuf, String)> = Vec::new();
    let mut count = 0usize;
    for path in examples() {
        count += 1;
        let src = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                failed.push((path, format!("read error: {e}")));
                continue;
            }
        };
        if let Err(e) = parse(&src) {
            failed.push((path, format!("parse error: {e}")));
        }
    }
    assert!(count > 0, "expected at least one .neu fixture");
    assert!(
        failed.is_empty(),
        "examples that failed to parse: {}\n{}",
        failed.len(),
        failed
            .iter()
            .map(|(p, e)| format!("  {} -- {e}", p.display()))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn every_example_schedules_or_returns_typed_error() {
    // Every shipped example must schedule cleanly unless it is on the
    // EXPECT_SCHEDULE_ERR allowlist, in which case it must return a
    // typed Err (never panic). This bites both ways: a regression that
    // breaks scheduling of a good example fails, and an allowlist entry
    // whose example starts scheduling cleanly also fails (stale entry).
    let mut failed: Vec<(PathBuf, String)> = Vec::new();
    let mut count = 0usize;
    for path in examples() {
        count += 1;
        let src = std::fs::read_to_string(&path).expect("read");
        let Ok(prog) = parse(&src) else {
            continue; // covered by every_example_parses_clean
        };
        let path_str = path.to_string_lossy().replace('\\', "/");
        let expected_err = EXPECT_SCHEDULE_ERR
            .iter()
            .any(|suffix| path_str.ends_with(suffix));
        let result = schedule(&prog);
        if REQUIRES_STANDARD_PROVIDER
            .iter()
            .any(|suffix| path_str.ends_with(suffix))
        {
            if !matches!(&result, Err(ScheduleError::Elaboration { diagnostics, .. })
                if diagnostics.iter().any(|error| error.code.as_ref() == "dsl.foreign-provider-missing"))
            {
                failed.push((
                    path,
                    format!("expected a missing provider diagnostic, got {result:?}"),
                ));
            }
            continue;
        }
        match result {
            Ok(_) if expected_err => {
                failed.push((
                    path,
                    "expected schedule Err, got Ok (stale allowlist entry)".into(),
                ));
            }
            Err(e) if !expected_err => {
                failed.push((path, format!("schedule error: {e}")));
            }
            _ => {}
        }
    }
    assert!(count > 0, "expected at least one .neu fixture");
    assert!(
        failed.is_empty(),
        "examples with unexpected schedule outcome: {}\n{}",
        failed.len(),
        failed
            .iter()
            .map(|(p, e)| format!("  {} -- {e}", p.display()))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn every_example_denotes_or_returns_typed_error() {
    let mut count = 0usize;
    for path in examples() {
        count += 1;
        let src = std::fs::read_to_string(&path).expect("read");
        let Ok(prog) = parse(&src) else {
            continue;
        };
        let _ = denote(&prog);
    }
    assert!(count > 0);
}
