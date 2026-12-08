//! Exercise migration previews, copying, and grammar diagnostics through the CLI.

use std::{fs, process::Command};

use predicates::prelude::*;

fn neume() -> assert_cmd::Command {
    assert_cmd::Command::from_std(Command::new(env!("CARGO_BIN_EXE_neume")))
}

#[test]
fn checks_grammar_and_copies_unmodified_files_after_preview() {
    let directory = tempfile::tempdir().unwrap();
    let original = directory.path().join("scores");
    let copied = directory.path().join("copied");
    fs::create_dir(&original).unwrap();
    let score = b"# comment\r\nvoice lead on default = \"60\"\r\n";
    let book = b"Score\n\n```neume\n@bpm 100\n```\n";
    fs::write(original.join("score.neu"), score).unwrap();
    fs::write(original.join("score.md"), book).unwrap();
    neume()
        .args(["migrate", "--check"])
        .assert()
        .success()
        .stdout(predicate::str::contains("match_guard"));
    neume()
        .args(["migrate", "--from", "v0.1.0", "--to", "v0.2.0", "--dry-run"])
        .arg(&original)
        .assert()
        .success()
        .stdout(predicate::str::contains("checked"));
    neume()
        .args(["migrate", "--from", "v0.1.0", "--output"])
        .arg(&copied)
        .arg(&original)
        .assert()
        .success();
    assert_eq!(fs::read(original.join("score.neu")).unwrap(), score);
    assert_eq!(fs::read(copied.join("score.neu")).unwrap(), score);
    assert_eq!(fs::read(copied.join("score.md")).unwrap(), book);
}

#[test]
fn reports_bad_input_before_writing_any_files() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("scores");
    let copied = directory.path().join("copied");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("a.neu"), "@bpm 100\n").unwrap();
    fs::write(
        source.join("b.neu"),
        "let phrase = match 2 with\n    n if n > 1 -> \"60\"\n",
    )
    .unwrap();
    neume()
        .args(["migrate", "--from", "v0.1.0", "--output"])
        .arg(&copied)
        .arg(&source)
        .assert()
        .failure()
        .stderr(predicate::str::contains("b.neu:2:"))
        .stderr(predicate::str::contains("v0.1.0 syntax error"));
    assert!(!copied.exists());
}
