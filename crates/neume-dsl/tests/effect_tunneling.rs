//! Open calls and explicit masks across nested checked handler layers.

use neume_dsl::{ElaboratedProgramCodec, compile, parse, schedule};
use neume_package::{PackageRegistry, PackageValue, RegistryId, RegistrySnapshot};

const DELAY: &str = include_str!("../../../examples/small/effects/masked_delay.neu");
const PANEL: &str = r"
effect panel.read(): Integer
reading(n: Integer) = handler(panel, read=fn() => resume(n))
";

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.effect-tunneling").unwrap()).snapshot()
}

fn answer(source: &str, expected: i64) {
    let expanded = compile(&format!("{PANEL}{source}"), &registry()).unwrap();
    let answer = expanded
        .definitions
        .iter()
        .find(|(name, _)| name == "answer")
        .unwrap();
    assert_eq!(answer.1.value, Some(PackageValue::Integer(expected)));
}

#[test]
fn layered_midi_uses_the_live_read_and_masked_offset_at_every_controller_value() {
    let program = parse(DELAY).unwrap();
    let scheduled = schedule(&program).unwrap();
    for (mapping, offset, ceiling) in [("feedback_cc", 8, 95), ("mix_cc", 16, 110)] {
        let expected = std::array::from_fn(|cc| (cc + offset).min(ceiling) as u8);
        assert_eq!(scheduled.midi_cc_maps[mapping], expected);
    }
    let formatted = neume_dsl::unparse::unparse(&program);
    assert_eq!(
        schedule(&parse(&formatted).unwrap()).unwrap().midi_cc_maps,
        scheduled.midi_cc_maps
    );
    let expanded = compile(DELAY, &registry()).unwrap();
    assert!(expanded.canonical().contains("tunnel_except []"));
    assert_eq!(
        ElaboratedProgramCodec::decode(&ElaboratedProgramCodec::encode(&expanded).unwrap())
            .unwrap(),
        expanded
    );
}

#[test]
fn open_application_tunnels_its_body_while_arguments_and_later_reads_stay_local() {
    answer(
        r"
local(work: Function[Integer, Integer] !{| rest}) = handle(reading(2), (work)(perform panel.read()) + perform panel.read())
callback(n: Integer) = n + perform panel.read() + perform panel.read()
answer = handle(reading(20), local(callback))
",
        44,
    );
}

#[test]
fn an_explicit_instance_in_an_open_callback_row_stays_visible() {
    answer(
        r"
effect desk.read(): Integer
with_panel(work: Function[Integer] !{panel | rest}) = handle(compose_handlers(handler(desk, read=fn() => resume(100)), reading(2)), work())
callback = fn() => perform panel.read() + perform desk.read()
answer = handle(handler(desk, read=fn() => resume(20)), with_panel(callback))
",
        22,
    );
}

#[test]
fn a_handler_factory_specializes_clause_effects_when_the_handler_is_installed() {
    answer(
        r"
effect button.read(): Integer
on_press(work: Function[Integer] !{| rest}) = handler(button, read=fn() => resume(work()))
hardware = fn() => perform panel.read()
answer = handle(reading(20), handle(on_press(hardware), perform button.read()))
",
        20,
    );
}

#[test]
fn an_open_clause_and_its_resumed_computation_both_keep_their_own_routing() {
    answer(
        r"
effect button.read(): Integer
on_press(work: Function[Integer] !{| rest}) = handler(button, read=fn() => resume(work()))
preview(work: Function[Integer] !{| rest}) = handle(compose_handlers(reading(100), on_press(work)), perform button.read() + perform panel.read())
hardware = fn() => perform panel.read()
answer = handle(reading(20), preview(hardware))
",
        120,
    );
}

#[test]
fn masking_skips_matching_layers_and_keeps_later_unmasked_requests_local() {
    answer(
        r"
effect other.read(): Integer
skip_once = fn() => mask(panel, perform panel.read() + perform other.read())
answer = handle(handler(other, read=fn() => resume(100)), handle(compose_handlers(reading(3), reading(2), reading(1)), skip_once() + mask(panel, mask(panel, perform panel.read())) + perform panel.read()))
",
        106,
    );
}

#[test]
fn a_masked_callback_passes_an_open_layer_before_spending_its_explicit_skip() {
    answer(
        r"
relay(work: Function[Integer] !{| rest}) = handle(reading(100), work())
callback = fn() => mask(panel, perform panel.read())
answer = handle(compose_handlers(reading(20), reading(2)), relay(callback))
",
        20,
    );
}

#[test]
fn masking_counts_matching_partial_layers_and_preserves_branch_state() {
    let source = r"
effect tap.read(): Integer
effect tap.step(Integer): Integer
outer = handler(tap, read=fn() => resume(7), step=fn(n) => resume(n))
middle = handler(tap, read=fn() => resume(10), step=fn(n) => resume(n))
inner = handler(tap, {state=5, forward=[:read]}, step=fn(current, step) => resume(current, current + step))
answer = handle(compose_handlers(outer, middle, inner), let before = perform tap.step(2) in let read = mask(tap, mask(tap, perform tap.read())) in before + read + perform tap.step(0))
";
    let expanded = compile(source, &registry()).unwrap();
    let answer = expanded
        .definitions
        .iter()
        .find(|(name, _)| name == "answer")
        .unwrap();
    assert_eq!(answer.1.value, Some(PackageValue::Integer(19)));
}

#[test]
fn rejects_masks_without_an_outer_handler_and_ambiguous_open_rows() {
    for (source, code) in [
        (
            "bad = handle(reading(2), mask(panel, perform panel.read()))",
            "dsl.unhandled-effects",
        ),
        (
            "bad = with instance dial : panel in mask(dial, perform dial.read())",
            "dsl.effect-instance-escape",
        ),
        (
            "bad(work: Function[Integer] !{| rest}) = mask(panel, work())",
            "dsl.mask-open-row",
        ),
        ("bad = mask(panel)", "dsl.mask-shape"),
        ("bad = mask(unknown, 1)", "dsl.unknown-effect-instance"),
        (
            "own(work: Function[Integer] !{| rest}) = work() + perform panel.read()\nbad(work: Function[Integer] !{| rest}) = own(work)",
            "dsl.effect-tunnel-overlap",
        ),
    ] {
        let errors = compile(&format!("{PANEL}{source}\n"), &registry()).unwrap_err();
        assert!(
            errors.iter().any(|diag| diag.code.as_ref() == code),
            "{errors:#?}"
        );
    }
}
