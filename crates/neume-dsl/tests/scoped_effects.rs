//! Nominal lexical effects and explicit forwarding through handler layers.

use neume_dsl::{ElaboratedProgramCodec, compile, parse, schedule};
use neume_package::{PackageRegistry, PackageValue, RegistryId, RegistrySnapshot};

const DELAY: &str = include_str!("../../../examples/small/effects/layered_delay.neu");

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.scoped-effects").unwrap()).snapshot()
}

fn rejects(source: &str, code: &str) {
    let errors = compile(source, &registry()).unwrap_err();
    assert!(
        errors.iter().any(|diag| diag.code.as_ref() == code),
        "{errors:#?}"
    );
}

fn integer(source: &str, name: &str) -> Option<PackageValue> {
    let expanded = compile(source, &registry()).unwrap();
    expanded
        .definitions
        .into_iter()
        .find(|(key, _)| key == name)
        .unwrap()
        .1
        .value
}

#[test]
fn layered_delay_prepares_both_closed_midi_curves() {
    let program = parse(DELAY).unwrap();
    let expected = schedule(&program).unwrap();
    assert_eq!(
        expected.midi_cc_maps["feedback_cc"],
        std::array::from_fn(|cc| (cc as u8).min(95))
    );
    assert_eq!(
        expected.midi_cc_maps["mix_cc"],
        std::array::from_fn(|cc| (cc as u8).min(110))
    );
    let formatted = neume_dsl::unparse::unparse(&program);
    assert!(formatted.contains("with instance feedback : panel in\n    let layers"));
    let round_trip = parse(&formatted).unwrap();
    assert_eq!(
        schedule(&round_trip).unwrap().midi_cc_maps,
        expected.midi_cc_maps
    );

    let expanded = compile(DELAY, &registry()).unwrap();
    let bytes = ElaboratedProgramCodec::encode(&expanded).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&bytes).unwrap(), expanded);
}

#[test]
fn shadowed_instances_keep_their_distinct_lexical_handlers() {
    let source = r"
effect reader.read(): Integer
answer = with instance cell : reader in let read_outer = fn() => perform cell.read() in handle(handler(cell, read=fn() => resume(3)), with instance cell : reader in handle(handler(cell, read=fn() => resume(7)), read_outer() + perform cell.read()))
";
    assert_eq!(integer(source, "answer"), Some(PackageValue::Integer(10)));
}

#[test]
fn a_private_instance_can_stay_encapsulated_inside_a_closed_function() {
    let source = r"
effect reader.read(): Integer
make(n: Integer) = with instance cell : reader in let stored = handler(cell, read=fn() => resume(n)) in fn(offset: Integer) => handle(stored, perform cell.read() + offset)
low = make(3)
high = make(7)
answer = low(1) + high(2)
";
    assert_eq!(integer(source, "answer"), Some(PackageValue::Integer(13)));
}

#[test]
fn forwarding_reinstalls_the_stateful_layer_before_later_requests() {
    let source = r"
effect panel.read(): Integer
effect panel.bump(Integer): Integer
base = handler(panel, read=fn() => resume(20), bump=fn(n) => resume(n))
overlay = handler(panel, {state=10, forward=[:read]}, bump=fn(current, step) => resume(current, current + step))
sample(step: Integer) = let before = perform panel.bump(step) in let incoming = perform panel.read() in before + incoming + perform panel.bump(1)
answer = handle(base, handle(overlay, sample(3)))
stacked = handle(compose_handlers(base, overlay), sample(3))
";
    assert_eq!(integer(source, "answer"), Some(PackageValue::Integer(43)));
    assert_eq!(integer(source, "stacked"), Some(PackageValue::Integer(43)));
}

#[test]
fn instance_parameters_specialize_callback_rows_and_forward_ambient_requests() {
    let source = r"
effect panel.read(): Integer
effect accent.read(): Integer
reader(dial: Instance[panel], n: Integer) = handler(dial, read=fn() => resume(n))
run(dial: Instance[panel], work: Function[Integer, Integer] !{dial | rest}) = handle(reader(dial, 3), work(0))
result = with instance dial : panel in run(dial, fn(n) => n + perform dial.read() + perform accent.read())
";
    rejects(source, "dsl.unhandled-effects");
    let closed = source.replace(
        "result = with instance dial : panel in run(dial, fn(n) => n + perform dial.read() + perform accent.read())",
        "result = handle(handler(accent, read=fn() => resume(7)), with instance dial : panel in run(dial, fn(n) => n + perform dial.read() + perform accent.read()))",
    );
    assert_eq!(integer(&closed, "result"), Some(PackageValue::Integer(10)));
}

#[test]
fn the_same_factory_targets_global_and_scoped_instances_independently() {
    let source = r"
effect panel.read(): Integer
accept(dial: Instance[panel], n: Integer) = handler(dial, read=fn() => resume(n))
request(dial: Instance[panel]) = perform dial.read()
answer = with instance local : panel in handle(compose_handlers(accept(panel, 4), accept(local, 9)), (request)(local) + request(panel))
";
    assert_eq!(integer(source, "answer"), Some(PackageValue::Integer(13)));
}

#[test]
fn composed_stacks_handle_effects_introduced_by_inner_clauses_in_order() {
    let source = r"
effect panel.read(): Integer
effect replay.read(): Integer
effect cap.read(): Integer
source = handler(panel, read=fn() => resume(perform replay.read()))
fallback = handler(replay, read=fn() => resume(perform cap.read()))
ceiling = handler(cap, read=fn() => resume(45))
base = compose_handlers(ceiling, fallback)
layers = compose_handlers(base, source)
answer = handle(layers, perform panel.read())
";
    assert_eq!(integer(source, "answer"), Some(PackageValue::Integer(45)));
    rejects(
        &source.replace(
            "compose_handlers(base, source)",
            "compose_handlers(source, base)",
        ),
        "dsl.unhandled-effects",
    );
}

#[test]
fn rejects_mismatched_instances_bad_composition_and_stack_escape() {
    let declarations = "\
effect panel.read(): Integer
effect other.read(): Integer
source(dial: Instance[panel]) = handler(dial, read=fn() => resume(3))
";
    for (body, code) in [
        ("bad = source(other)", "dsl.effect-instance-interface"),
        ("bad = source(3)", "dsl.effect-instance-argument"),
        (
            "bad(dial: Instance[unknown]) = 3",
            "dsl.unknown-effect-interface",
        ),
        (
            "bad = compose_handlers(source(panel), 3)",
            "dsl.handler-type",
        ),
        (
            "bad = compose_handlers(source(panel))",
            "dsl.handler-composition-shape",
        ),
        (
            "bad = compose_handlers(handler(panel, Integer, read=fn() => 1), handler(panel, Bool, read=fn() => true))",
            "dsl.handler-answer-type",
        ),
        (
            "bad = with instance local : panel in compose_handlers(source(panel), source(local))",
            "dsl.effect-instance-escape",
        ),
    ] {
        rejects(&format!("{declarations}{body}\n"), code);
    }
}

#[test]
fn a_partial_handler_preserves_an_open_callback_row() {
    let source = r"
effect panel.read(): Integer
effect panel.bump(Integer): Integer
base = handler(panel, read=fn() => resume(10), bump=fn(n) => resume(n))
overlay = handler(panel, {forward=[:read]}, bump=fn(n) => resume(n + 1))
layer : Function[Function[Integer, Integer] !{panel | rest}, Integer] !{panel | rest}
layer(work) = handle(overlay, work(0))
sample(n: Integer) = perform panel.bump(perform panel.read()) + n
answer = handle(base, layer(sample))
";
    assert_eq!(integer(source, "answer"), Some(PackageValue::Integer(11)));
}

#[test]
fn a_scoped_handler_can_leave_an_ambient_open_row_in_place() {
    let source = r"
effect reader.read(): Integer
effect accent.read(): Integer
run : Function[Function[Integer, Integer] !{| rest}, Integer] !{| rest}
run(work) = with instance cell : reader in handle(handler(cell, read=fn() => resume(3)), work(0) + perform cell.read())
other(n: Integer) = perform accent.read() + n
answer = handle(handler(accent, read=fn() => resume(7)), run(other))
";
    assert_eq!(integer(source, "answer"), Some(PackageValue::Integer(10)));
}

#[test]
fn a_scoped_instance_can_produce_a_voice_pattern() {
    let source = r#"
effect reader.shift(): Integer
voice pulse on lead = (with instance nudge : reader in handle(handler(nudge, shift=fn() => resume(2)), "C4 E4" |> transpose(perform nudge.shift()))) |> transpose(1)
"#;
    let program = parse(source).unwrap();
    let rendered = schedule(&program).unwrap();
    let plain =
        schedule(&parse("voice pulse on lead = \"C4 E4\" |> transpose(3)\n").unwrap()).unwrap();
    assert_eq!(rendered.voices, plain.voices);
    let canonical = parse(&neume_dsl::unparse::unparse(&program)).unwrap();
    assert_eq!(schedule(&canonical).unwrap().voices, rendered.voices);
}

#[test]
fn rejects_local_escape_and_ambiguous_forwarding() {
    for (body, code) in [
        (
            "answer = with instance cell : absent in 1",
            "dsl.unknown-effect-interface",
        ),
        (
            "answer = with instance cell : panel in perform cell.read()",
            "dsl.effect-instance-escape",
        ),
        (
            "answer = with instance cell : panel in {later=fn() => perform cell.read()}",
            "dsl.effect-instance-escape",
        ),
        (
            "answer = with instance cell : panel in handler(cell, {forward=[:shape]}, read=fn() => resume(3))",
            "dsl.effect-instance-escape",
        ),
        (
            "answer = with instance cell : panel in handle(handler(cell, {forward=[:shape]}, read=fn() => resume(3)), perform cell.read())",
            "dsl.effect-instance-escape",
        ),
        (
            "answer = perform cell.read()",
            "dsl.unknown-effect-operation",
        ),
        (
            "h = handler(panel, {forward=read}, shape=fn(n) => resume(n))",
            "dsl.handler-forward-syntax",
        ),
        (
            "h = handler(panel, {forward=[:read, :read]}, shape=fn(n) => resume(n))",
            "dsl.duplicate-handler-forward",
        ),
        (
            "h = handler(panel, {forward=[:missing]}, shape=fn(n) => resume(n))",
            "dsl.unknown-handler-forward",
        ),
        (
            "h = handler(panel, {forward=[:read]}, read=fn() => resume(3), shape=fn(n) => resume(n))",
            "dsl.handler-forward-overlap",
        ),
        (
            "h = handler(panel, {forward=[]}, shape=fn(n) => resume(n))",
            "dsl.missing-handler-clause",
        ),
        (
            "h = handler(panel, {forward=[:read]}, shape=fn(n) => resume(n))\nanswer = handle(h, perform panel.read())",
            "dsl.unhandled-effects",
        ),
    ] {
        rejects(
            &format!(
                "effect panel.read(): Integer\neffect panel.shape(Integer): Integer\n{body}\n"
            ),
            code,
        );
    }
}
