//! Open rows, reusable handlers and delimited resumptions in prepared scores.

use neume_dsl::{ElaboratedProgramCodec, compile, parse, schedule};
use neume_package::{PackageRegistry, PackageValue, RegistryId, RegistrySnapshot};

const DELAY: &str = include_str!("../../../examples/small/effects/open_delay.neu");

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.open-effects").unwrap()).snapshot()
}

fn rejects(source: &str, expected: &str) {
    let errors = compile(source, &registry()).unwrap_err();
    assert!(
        errors.iter().any(|error| error.code.as_ref() == expected),
        "{errors:#?}"
    );
}

#[test]
fn open_delay_round_trips_and_prepares_all_midi_values() {
    let program = parse(DELAY).unwrap();
    let scheduled = schedule(&program).unwrap();
    assert!(scheduled.voices.contains_key("pulse"));
    let clamped = std::array::from_fn(|cc| (cc as u8).min(95));
    assert_eq!(scheduled.midi_cc_maps["delay_cc"], clamped);
    let round_trip = parse(&neume_dsl::unparse::unparse(&program)).unwrap();
    assert_eq!(
        schedule(&round_trip).unwrap().midi_cc_maps["delay_cc"],
        clamped
    );

    let expanded = compile(DELAY, &registry()).unwrap();
    let canonical = expanded.canonical();
    assert!(canonical.contains("effect-tail:rest[pedal]"), "{canonical}");
    let soundcheck = expanded
        .definitions
        .iter()
        .find(|(name, _)| name == "soundcheck")
        .unwrap();
    assert_eq!(soundcheck.1.value, Some(PackageValue::Integer(72)));
    let bytes = ElaboratedProgramCodec::encode(&expanded).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&bytes).unwrap(), expanded);
}

#[test]
fn one_shot_handlers_can_postprocess_or_finish_the_delimited_answer() {
    let source = r"
effect tap.read(Integer): Integer
policy = handler(tap, Integer, read=fn(n) => if n == 0 then 9 else resume(n) + 1)
pair(n: Integer) = perform tap.read(n) + perform tap.read(2)
prefix(n: Integer) = if n > 100 then 100 else n
map(cc: Integer) = handle(policy, pair(prefix(cc))) + 8
route knobs cc 74 -> repeats.'feedback' using map
";
    let table = schedule(&parse(source).unwrap()).unwrap().midi_cc_maps["map"];
    assert_eq!(
        table[0], 17,
        "finishing the handler skips the second request but leaves the outer sum"
    );
    assert_eq!(
        table[3], 15,
        "both suspended requests get their own one-shot resumption"
    );
    assert_eq!(table[127], 112);
}

#[test]
fn the_same_open_function_accepts_distinct_rows_and_a_pure_callback() {
    let source = r"
effect left.read(): Integer
effect right.read(): Integer
relay : Function[Function[Integer, Integer] !{| rest}, Integer] !{| rest}
relay(work) = work(0)
forward : Function[Function[Integer, Integer] !{| other}, Integer] !{| other}
forward(work) = relay(work)
a(n: Integer) = perform left.read() + n
b(n: Integer) = perform right.read() + n
pure(n: Integer) = n + 5
map(cc: Integer) = handle(handler(left, read=fn() => resume(cc)), forward(a)) + handle(handler(right, read=fn() => resume(9)), forward(b)) + forward(pure)
clip(n: Integer) = if n > 100 then 100 else n
final_map(cc: Integer) = map(clip(cc))
route knobs cc 74 -> repeats.'feedback' using final_map
";
    let table = schedule(&parse(source).unwrap()).unwrap().midi_cc_maps["final_map"];
    assert_eq!(table[20], 34);
    assert_eq!(table[127], 114);
}

#[test]
fn outer_operations_remain_available_after_a_non_tail_resume() {
    let source = r"
effect amp.read(Integer): Integer
effect trim.read(): Integer
inner = handler(amp, Integer, read=fn(n) => resume(n) + perform trim.read())
pair(n: Integer) = perform amp.read(n) + perform amp.read(2)
mapped(cc: Integer) = handle(handler(trim, read=fn() => resume(3)), handle(inner, pair(cc)))
bounded(n: Integer) = if n > 100 then 100 else n
curve(cc: Integer) = mapped(bounded(cc))
route knobs cc 74 -> repeats.'feedback' using curve
";
    let table = schedule(&parse(source).unwrap()).unwrap().midi_cc_maps["curve"];
    assert_eq!(table[10], 18);
}

#[test]
fn handler_answer_can_remain_generic_across_score_shapes() {
    let source = r#"
effect knob.read(): Integer
knob_at(n: Integer) = handler(knob, read=fn() => resume(n))
transpose_by(n: Integer) = "C4 E4" |> transpose(perform knob.read() + n)
voice lead on keys = handle(knob_at(2), transpose_by(0))
"#;
    let scheduled = schedule(&parse(source).unwrap()).unwrap();
    let plain =
        schedule(&parse("voice lead on keys = \"C4 E4\" |> transpose(2)\n").unwrap()).unwrap();
    assert_eq!(scheduled.voices, plain.voices);
}

#[test]
fn a_shared_remainder_cannot_be_rebound_when_it_is_still_open() {
    let source = r"
effect knob.read(): Integer
both : Function[Function[Integer, Integer] !{| rest}, Function[Integer, Integer] !{| rest}, Integer] !{| rest}
both(first, second) = first(0) + second(0)
bridge(first: Function[Integer, Integer] !{| left}, second: Function[Integer, Integer] !{| right}) = both(first, second)
";
    rejects(source, "dsl.call-type-mismatch");
}

#[test]
fn independent_remainders_can_be_inferred_and_handled_separately() {
    let source = r"
effect left.read(): Integer
effect right.read(): Integer
combine : Function[Function[Integer] !{| a}, Function[Integer] !{| b}, Integer]
combine(first, second) = first() + second()
first = fn() => perform left.read()
second = fn() => perform right.read()
left_at(n: Integer) = handler(left, read=fn() => resume(n))
right_at(n: Integer) = handler(right, read=fn() => resume(n))
answer = handle(left_at(7), handle(right_at(9), combine(first, second)))
";
    let expanded = compile(source, &registry()).unwrap();
    assert_eq!(
        expanded
            .definitions
            .iter()
            .find(|(name, _)| name == "answer")
            .unwrap()
            .1
            .value,
        Some(PackageValue::Integer(16))
    );
}

#[test]
fn long_chains_of_explicit_resumptions_hit_the_preparation_budget() {
    use std::fmt::Write as _;

    let mut source = String::from(
        "effect knob.read(Integer): Integer\nknob_at = handler(knob, read=fn(n) => resume(n))\nstep0(n: Integer) = n\n",
    );
    for index in 1..=200 {
        writeln!(
            source,
            "step{index}(n: Integer) = step{}(perform knob.read(n))",
            index - 1
        )
        .unwrap();
    }
    source.push_str("answer = handle(knob_at, step200(0))\n");
    rejects(&source, "dsl.expansion-budget");
}

#[test]
fn rejects_leaking_rows_and_invalid_resumptions() {
    for (body, code) in [
        ("f(n: Integer) = resume(n)", "dsl.resumption-scope"),
        (
            "bad = handler(knob, Integer, read=fn() => resume(true))",
            "dsl.resumption-type",
        ),
        (
            "bad = handler(knob, Integer, read=fn() => resume(1) + resume(2))",
            "dsl.resumption-count",
        ),
        (
            "bad = handler(knob, Integer, read=fn() => let lazy = fn(x: Integer) => resume(x) in lazy(1))",
            "dsl.resumption-scope",
        ),
        (
            "bad = handler(knob, read=fn() => if true then 42 else resume(2))",
            "dsl.conditional-type",
        ),
        (
            "use_integer = handler(knob, Integer, read=fn() => resume(0))\nbad = handle(use_integer, true)",
            "dsl.handler-answer-type",
        ),
        (
            "relay : Function[Function[Integer, Integer] !{| rest}, Integer] !{}\nrelay(work) = work(0)",
            "dsl.effect-row-mismatch",
        ),
        (
            "relay(work: Function[Integer, Integer] !{| rest lacks knob}) = work(0)\nfrom_knob(n: Integer) = perform knob.read()\nbad = relay(from_knob)",
            "dsl.call-type-mismatch",
        ),
        (
            "relay(work: Function[Integer, Integer] !{| rest}) = work(0)\nfrom_knob(n: Integer) = perform knob.read()\nmap(n: Integer) = relay(from_knob)\nroute knobs cc 5 -> repeats.feedback using map",
            "dsl.unhandled-effects",
        ),
    ] {
        rejects(&format!("effect knob.read(): Integer\n{body}\n"), code);
    }
}
