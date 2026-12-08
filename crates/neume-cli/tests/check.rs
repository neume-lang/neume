//! End-to-end goldens for `neume check`.

use assert_cmd::Command;

#[test]
fn parallel_fifths_exit_nonzero_and_match_the_golden() {
    let example =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/parallel_fifths.neu");
    Command::cargo_bin("neume")
        .unwrap()
        .args(["check", example.to_str().unwrap()])
        .assert()
        .code(1)
        .stdout(include_str!("golden/check_parallel_fifths.txt"))
        .stderr("");
}

#[test]
fn clean_counterpoint_exits_zero_and_matches_the_golden() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("clean.neu");
    std::fs::write(
        &source,
        "bus counterpoint : synth 'default'\n\
         voice lower on counterpoint = \"48 50\"\n\
         voice upper on counterpoint = \"52 53\"\n",
    )
    .unwrap();

    Command::cargo_bin("neume")
        .unwrap()
        .args(["check", source.to_str().unwrap()])
        .assert()
        .success()
        .stdout(include_str!("golden/check_clean.txt"))
        .stderr("");
}

#[test]
fn failing_check_json_is_complete_even_when_exit_status_is_one() {
    let example =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/parallel_fifths.neu");
    let output = Command::cargo_bin("neume")
        .unwrap()
        .args(["check", example.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["status"], "failed");
    assert!(
        value["violation_count"]
            .as_u64()
            .is_some_and(|count| count > 0)
    );
    assert!(value["violations"][0]["voices"].is_array());
}

#[test]
fn typed_draft_reports_goals_but_cannot_be_scheduled() {
    let draft = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/drafts/typed-holes.neu");
    let output = Command::cargo_bin("neume")
        .unwrap()
        .arg("check")
        .arg(&draft)
        .args(["--types", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["status"], "draft");
    assert_eq!(value["holes"][0]["name"], "count");
    assert_eq!(value["holes"][0]["expected"]["kind"], "integer");
    assert_eq!(value["holes"][1]["expected"]["kind"], "pattern");
    Command::cargo_bin("neume")
        .unwrap()
        .arg("parse")
        .arg(draft)
        .assert()
        .failure()
        .stderr(predicates::str::contains("?count"));
}

#[test]
fn a_functor_can_use_an_imported_module_and_signature() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("lengths.neu"),
        "export Length, Warmup\nsignature Length where\n    copies : Integer\nmodule Warmup : Length where\n    copies = 2\n",
    )
    .unwrap();
    let score = dir.path().join("set.neu");
    std::fs::write(
        &score,
        "import 'lengths.neu'\nmodule Extend(Source : Length) : Length where\n    copies = Source.copies + 1\nmodule Tonight = Extend(Warmup)\nvoice lead on default = \"60\" |> scan(count=Tonight.copies, step=transpose(2))\n",
    )
    .unwrap();
    Command::cargo_bin("neume")
        .unwrap()
        .arg("parse")
        .arg(score)
        .assert()
        .success();
}
