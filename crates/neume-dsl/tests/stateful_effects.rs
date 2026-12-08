//! Private handler state, bounded resumptions and live controller transitions.

use neume_dsl::schedule::{MIDI_CC_TRANSITION_BYTES, MIDI_CC_VALUES};
use neume_dsl::{ElaboratedProgramCodec, compile, parse, schedule};
use neume_package::{PackageRegistry, PackageValue, RegistryId, RegistrySnapshot};

const BRANCHING: &str = include_str!("../../../examples/small/effects/branching_phrase.neu");
const DELAY: &str = include_str!("../../../examples/small/effects/stateful_delay.neu");

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.stateful-effects").unwrap()).snapshot()
}

fn rejects(source: &str, expected: &str) {
    let errors = compile(source, &registry()).unwrap_err();
    assert!(
        errors.iter().any(|error| error.code.as_ref() == expected),
        "{errors:#?}",
    );
}

#[test]
fn branching_score_layers_two_independent_transpositions() {
    let program = parse(BRANCHING).unwrap();
    let scheduled = schedule(&program).unwrap();
    let literal = schedule(
        &parse(
            "voice answer on bells = (\"C4 ~ E4 G4\" |> transpose(2)) || (\"C4 ~ E4 G4\" |> transpose(5))\n",
        ).unwrap(),
    ).unwrap();
    assert_eq!(scheduled.voices, literal.voices);

    let round_trip = parse(&neume_dsl::unparse::unparse(&program)).unwrap();
    assert_eq!(schedule(&round_trip).unwrap().voices, scheduled.voices);
    let expanded = compile(BRANCHING, &registry()).unwrap();
    let encoded = ElaboratedProgramCodec::encode(&expanded).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&encoded).unwrap(), expanded);
}

#[test]
fn resuming_without_new_state_reuses_the_original_snapshot() {
    let source = r"
effect split.pick(): Integer
effect split.read(): Integer
fork = handler(split, Integer, {state=3, resumes=2}, pick=fn(held) => resume(1, 10) + resume(2), read=fn(held) => resume(held))
phrase(n: Integer) = perform split.pick() + perform split.read() + n
answer = handle(fork, phrase(0))
again = handle(fork, phrase(0))
";
    let expanded = compile(source, &registry()).unwrap();
    for name in ["answer", "again"] {
        let (_, definition) = expanded
            .definitions
            .iter()
            .find(|(key, _)| key == name)
            .unwrap();
        assert_eq!(definition.value, Some(PackageValue::Integer(16)));
    }
}

#[test]
fn state_threads_through_requests_to_outer_handlers() {
    let source = r"
effect cell.push(Integer): Integer
effect cell.read(): Integer
effect outer.read(): Integer
local = handler(cell, {state={n=0}}, push=fn(held, next) => resume(held.n, {n=next}), read=fn(held) => resume(held.n))
body(n: Integer) = let before = perform cell.push(n) in let external = perform outer.read() in before + external + perform cell.read()
answer = handle(handler(outer, read=fn() => resume(5)), handle(local, body(7)))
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
        Some(PackageValue::Integer(12)),
    );
}

#[test]
fn nested_branching_still_obeys_the_outer_resumption_limit() {
    let source = r"
effect outer.read(): Integer
effect inner.pick(): Integer
double = handler(inner, Integer, {resumes=2}, pick=fn() => resume(1) + resume(2))
once = handler(outer, Integer, read=fn() => handle(double, resume(perform inner.pick())))
body(n: Integer) = perform outer.read() + n
answer = handle(once, body(0))
";
    rejects(source, "dsl.resumption-count");
}

#[test]
fn a_zero_shot_clause_can_finish_with_its_state() {
    let source = r"
effect stop.read(): Integer
cut = handler(stop, Integer, {state=7, resumes=0}, read=fn(held) => held)
body(n: Integer) = perform stop.read() + n
answer = handle(cut, body(2))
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
        Some(PackageValue::Integer(7)),
    );
}

#[test]
fn preparing_a_stateful_cc_route_checks_every_transition() {
    let program = parse(DELAY).unwrap();
    let scheduled = schedule(&program).unwrap();
    let table = &scheduled.midi_cc_transitions["slew_cc"];
    assert_eq!(table.len(), MIDI_CC_TRANSITION_BYTES);
    assert!(scheduled.midi_cc_maps.is_empty());
    for state in 0..MIDI_CC_VALUES {
        for input in 0..MIDI_CC_VALUES {
            let expected = input.clamp(state.saturating_sub(8), state + 8) as u8;
            let index = 2 * (state * MIDI_CC_VALUES + input);
            assert_eq!(table[index..index + 2], [expected, expected]);
        }
    }

    let expanded = compile(DELAY, &registry()).unwrap();
    let encoded = ElaboratedProgramCodec::encode(&expanded).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&encoded).unwrap(), expanded);
}

#[test]
fn rejects_invalid_state_and_shot_bounds_before_playback() {
    for (body, code) in [
        (
            "bad = handler(cell, Integer, {state=0}, read=fn() => resume(0))",
            "dsl.handler-clause-type",
        ),
        (
            "bad = handler(cell, Integer, {state=0}, read=fn(held) => resume(0, true))",
            "dsl.resumption-state",
        ),
        (
            "bad = handler(cell, Integer, read=fn() => resume(0, 1))",
            "dsl.resumption-state",
        ),
        (
            "bad = handler(cell, Integer, {state=fn() => 1}, read=fn(held) => resume(1))",
            "dsl.handler-state-type",
        ),
        (
            "bad = handler(cell, Integer, {resumes=17}, read=fn() => 1)",
            "dsl.resumption-limit",
        ),
        (
            "bad = handler(cell, Integer, {resumes=2}, read=fn() => resume(0) + resume(1) + resume(2))",
            "dsl.resumption-count",
        ),
        (
            "bad = handler(cell, Integer, {resumes=0}, read=fn() => resume(0))",
            "dsl.resumption-count",
        ),
        (
            "advance(prior: Integer, input: Integer) = (input, prior + 1)\nroute knobs cc 74 -> repeats.feedback using advance",
            "dsl.midi-mapping-value",
        ),
    ] {
        rejects(&format!("effect cell.read(): Integer\n{body}\n"), code);
    }
}
