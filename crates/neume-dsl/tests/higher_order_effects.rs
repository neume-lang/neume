//! Computation arguments, request-site elaboration, and scoped overrides.

use neume_dsl::{ElaboratedProgramCodec, compile, parse, schedule};
use neume_package::{PackageRegistry, PackageValue, RegistryId, RegistrySnapshot};

const DELAY: &str = include_str!("../../../examples/small/effects/override_delay.neu");
const CONTROL: &str = r"
effect dial.read(): Integer
reading(value: Integer) = handler(dial, read=fn() => resume(value))
read_dial = fn() => perform dial.read()
";

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.higher-order-effects").unwrap()).snapshot()
}

fn answer(source: &str, expected: i64) {
    let expanded = compile(&format!("{CONTROL}{source}"), &registry()).unwrap();
    let (_, answer) = expanded
        .definitions
        .iter()
        .find(|(name, _)| name == "answer")
        .unwrap();
    assert_eq!(answer.value, Some(PackageValue::Integer(expected)));
}

#[test]
fn temporary_override_prepares_every_controller_value_and_round_trips() {
    let program = parse(DELAY).unwrap();
    let scheduled = schedule(&program).unwrap();
    for (mapping, trim, ceiling) in [("feedback_cc", 8, 95), ("mix_cc", 12, 110)] {
        assert_eq!(
            scheduled.midi_cc_maps[mapping],
            std::array::from_fn(|value| (value + trim).min(ceiling) as u8)
        );
    }
    let formatted = neume_dsl::unparse::unparse(&program);
    assert!(formatted.contains("Function[Integer] !{dial}): Integer using shifted"));
    assert_eq!(
        schedule(&parse(&formatted).unwrap()).unwrap().midi_cc_maps,
        scheduled.midi_cc_maps
    );
    let expanded = compile(DELAY, &registry()).unwrap();
    assert!(expanded.canonical().contains("call(local::shifted,"));
    assert!(!expanded.canonical().contains("perform(preview.local,"));
    assert_eq!(
        ElaboratedProgramCodec::decode(&ElaboratedProgramCodec::encode(&expanded).unwrap())
            .unwrap(),
        expanded
    );
}

#[test]
fn the_console_preview_and_restored_monitor_both_shape_the_midi_mapping() {
    let source = include_str!("../../../examples/small/effects/suspended_delay.neu");
    let scheduled = schedule(&parse(source).unwrap()).unwrap();
    assert_eq!(
        scheduled.midi_cc_maps["feedback_cc"],
        std::array::from_fn(|cc| (cc + 8).min(95) as u8)
    );
    assert_eq!(
        scheduled.midi_cc_maps["mix_cc"],
        std::array::from_fn(|cc| (cc + 8).min(56) as u8)
    );

    let raised_monitor = source.replace("reading(24)", "reading(40)");
    let changed = schedule(&parse(&raised_monitor).unwrap()).unwrap();
    assert_eq!(changed.midi_cc_maps["feedback_cc"][80], 88);
    assert_eq!(changed.midi_cc_maps["mix_cc"][80], 72);
}

#[test]
fn nested_elaborations_read_where_requested_and_restore_each_enclosing_override() {
    answer(
        r"
effect preview.local(Integer, Function[Integer] !{dial}): Integer using shifted
shifted(change, work) = let current = perform dial.read() in handle(reading(current + change), work())
nested = fn() => perform preview.local(4, read_dial) + perform dial.read()
answer = with instance local : preview in handle(reading(10), perform local.local(2, nested) + perform dial.read())
",
        38,
    );
}

#[test]
fn higher_order_algebraic_handlers_run_clauses_outside_the_suspended_computation() {
    answer(
        r"
effect preview.local(Integer, Function[Integer] !{dial}): Integer
override_at_handler = handler(preview, local=fn(change, work) => let current = perform dial.read() in resume(handle(reading(current + change), work())))
answer = handle(reading(2), handle(override_at_handler, handle(reading(10), perform preview.local(3, read_dial) + perform dial.read())))
",
        15,
    );
}

#[test]
fn a_named_elaborator_runs_at_the_request_even_when_its_name_is_shadowed() {
    answer(
        r"
effect preview.local(Integer, Function[Integer] !{dial}): Integer using shifted
shifted(change, work) = let current = perform dial.read() in handle(reading(current + change), work())
answer = handle(reading(2), handle(reading(10), let shifted = fn() => 99 in perform preview.local(3, read_dial) + perform dial.read()))
",
        23,
    );
}

#[test]
fn an_unused_computation_argument_does_not_perform_its_latent_effects() {
    answer(
        r"
effect preview.skip(Integer, Function[Integer] !{dial}): Integer using keep_value
keep_value(value, unused) = value
answer = perform preview.skip(42, read_dial)
",
        42,
    );
}

#[test]
fn elaborated_pattern_requests_schedule_directly_in_voices_and_pipelines() {
    let source = r#"
effect placement.with_shift(Integer, Function[Pattern] !{dial}): Pattern using place
effect dial.read(): Integer
reading(value: Integer) = handler(dial, read=fn() => resume(value))
place(shift, work) = handle(reading(shift), work())
voice lead on keys = (perform placement.with_shift(2, fn() => "C4 E4" |> transpose(perform dial.read()))) |> transpose(1)
"#;
    let program = parse(source).unwrap();
    let actual = schedule(&program).unwrap();
    let expected =
        schedule(&parse("voice lead on keys = \"C4 E4\" |> transpose(3)\n").unwrap()).unwrap();
    assert_eq!(actual.voices, expected.voices);
    assert_eq!(
        schedule(&parse(&neume_dsl::unparse::unparse(&program)).unwrap())
            .unwrap()
            .voices,
        expected.voices
    );
}

#[test]
fn an_elaborator_can_call_another_elaborated_operation() {
    answer(
        r"
effect preview.local(Integer, Function[Integer] !{dial}): Integer using shifted
effect rehearsed.local(Integer, Function[Integer] !{dial}): Integer using fixed
shifted(change, work) = let current = perform dial.read() in handle(reading(change + current), work())
fixed(change, work) = handle(reading(10), perform preview.local(change, work))
answer = perform rehearsed.local(4, read_dial)
",
        14,
    );
}

#[test]
fn rejects_invalid_elaborators_and_unhandled_effects_they_introduce() {
    const DECLARATION: &str =
        "effect preview.local(Integer, Function[Integer] !{dial}): Integer using shifted\n";
    const VALID: &str = "shifted(n, work) = let current = perform dial.read() in handle(reading(current + n), work())\n";
    for (body, code) in [
        ("", "dsl.effect-elaborator-name"),
        ("shifted(n, work) = true\n", "dsl.effect-elaborator-type"),
        ("shifted(n) = n\n", "dsl.effect-elaborator-type"),
        ("shifted(n, work) = resume(n)\n", "dsl.resumption-scope"),
        (
            "shifted(n, work) = perform preview.local(n, work)\n",
            "dsl.effect-elaborator-name",
        ),
        (
            "effect preview.read(): Integer\n",
            "dsl.effect-elaborator-coverage",
        ),
        (
            "bad = handler(preview, local=fn(n, work) => resume(n))\n",
            "dsl.elaborated-instance-handler",
        ),
        (
            "bad = handle(preview, 2, local=fn(n, work) => n)\n",
            "dsl.elaborated-instance-handler",
        ),
        (
            "bad = perform preview.local(4, read_dial)\n",
            "dsl.unhandled-effects",
        ),
        (
            "bad = perform preview.local(4, fn() => 1)\n",
            "dsl.effect-argument-type",
        ),
    ] {
        let implementation = if body.is_empty() || body.starts_with("shifted") {
            ""
        } else {
            VALID
        };
        let errors = compile(
            &format!("{CONTROL}{DECLARATION}{implementation}{body}"),
            &registry(),
        )
        .unwrap_err();
        assert!(
            errors.iter().any(|diag| diag.code.as_ref() == code),
            "{errors:#?}"
        );
    }
    let open = "effect preview.local(Function[Integer] !{| rest}): Integer\n";
    let errors = compile(open, &registry()).unwrap_err();
    assert_eq!(errors[0].code.as_ref(), "dsl.effect-operation-type");
}
