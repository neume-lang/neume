//! Comparison and rejection tests for guarded choices and finite pattern scans.

use neume_core::MidiEvent;
use neume_dsl::{ScheduleError, eval::EvalError, parse, schedule, unparse};

#[test]
fn guarded_score_scan_matches_explicit_transformed_phrases() {
    let score = include_str!("../../../examples/small/voices/guarded_scan.neu");
    let program = parse(score).unwrap();
    let expected = schedule(
        &parse("voice lead on default = \"60 62\" >> \"62 64\" >> \"64 66\" >> \"66 68\"\n")
            .unwrap(),
    )
    .unwrap();
    let actual = schedule(&program).unwrap();
    assert_eq!(actual.voices, expected.voices);
    assert_eq!(
        schedule(&parse(&unparse(&program)).unwrap())
            .unwrap()
            .voices,
        actual.voices
    );
    let fallback =
        schedule(&parse(&score.replace("variation = 3", "variation = 1")).unwrap()).unwrap();
    assert_eq!(
        fallback.voices["lead"]
            .events()
            .iter()
            .map(MidiEvent::pitch)
            .collect::<Vec<_>>(),
        [60, 62]
    );
}

#[test]
fn guards_are_ordered_scoped_and_reject_a_reached_non_boolean() {
    let source = "let density = 2\nvoice lead on default = match density with\n    9 if 5 -> \"65\"\n    density if density > 2 -> missing\n    _ -> if density == 2 then \"60\" else missing\n";
    let schedule_score = |text| schedule(&parse(text).unwrap());
    let selected = schedule_score(source).unwrap();
    assert_eq!(selected.voices["lead"].events()[0].pitch(), 60);
    let bad = source.replace("density > 2", "density");
    assert!(matches!(
        schedule_score(&bad),
        Err(ScheduleError::PatternSelection { source: EvalError::TypeError { op, .. }, .. }) if op == "match guard"
    ));
    let unmatched = "voice lead on default = match 2 with\n    n if n > 3 -> \"60\"\n";
    assert!(matches!(
        schedule_score(unmatched),
        Err(ScheduleError::PatternSelection {
            source: EvalError::NoMatch { .. },
            ..
        })
    ));
}

#[test]
fn scan_counts_the_initial_phrase_and_refuses_out_of_range_counts() {
    let first_only =
        schedule(&parse("voice lead on default = \"60\" |> scan(1, transpose(2))\n").unwrap())
            .unwrap();
    let events = first_only.voices["lead"].events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].start_tick(), 0);
    for count in ["0", "1.5", "65"] {
        let program = parse(&format!(
            "voice lead on default = \"60\" |> scan({count}, transpose(2))\n"
        ))
        .unwrap();
        assert!(
            matches!(schedule(&program), Err(ScheduleError::PatternTransformError { transform, .. }) if transform == "scan")
        );
    }
}

#[test]
fn scan_accepts_labelled_arguments_and_a_lexically_bound_count() {
    let score = "voice lead on default = let phrases = 2 in \"60\" |> scan(step=transpose(7), count=phrases)\n";
    let program = parse(score).unwrap();
    let pitches: Vec<_> = schedule(&program).unwrap().voices["lead"]
        .events()
        .iter()
        .map(MidiEvent::pitch)
        .collect();
    assert_eq!(pitches, [60, 67]);
}
