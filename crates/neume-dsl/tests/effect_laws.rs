//! Finite laws and checked MIDI scene selection.

use neume_dsl::{CompileDiagnostic, Compiler, ExpandedProgram, parse};
use neume_package::{PackageRegistry, RegistryId};

const STATEFUL: &str = "
effect held.set(Integer): Integer
effect held.read(): Integer
state(initial: Integer) = handler(held, {state=initial}, set=fn(current, target) => resume(current, target), read=fn(current) => resume(current))
observed(initial: Integer, target: Integer) = let prior = perform held.set(target) in (prior, perform held.read())
expected(initial: Integer, target: Integer) = (perform held.read(), target)
effect law held.read_after_set = observed == expected
check law held.read_after_set using state over [[0, 8], range(0, 2)]
";

fn elaborate(source: &str) -> Result<ExpandedProgram, Vec<CompileDiagnostic>> {
    let registry = PackageRegistry::new(RegistryId::new("test.effect-laws").unwrap()).snapshot();
    Compiler::new(&registry).elaborate(&parse(source).unwrap())
}

#[test]
fn observes_identical_initial_state_and_the_effect_of_a_write() {
    let expanded = elaborate(STATEFUL).unwrap();
    assert_eq!(expanded.law_checks[0].cases, 6);
    let source = STATEFUL.replace("resume(current, target)", "resume(current, target + 1)");
    let error = &elaborate(&source).unwrap_err()[0];
    assert_eq!(error.code.as_ref(), "dsl.effect-law-violation");
    assert!(error.message.contains("for (0, 0)"), "{error}");
    assert!(error.message.contains("left returned [0,1]"), "{error}");
}

#[test]
fn rejects_invalid_domains_factories_and_law_signatures() {
    for (before, after, code) in [
        (
            "[[0, 8], range(0, 2)]",
            "[[], [0]]",
            "dsl.effect-law-domain",
        ),
        ("range(0, 2)", "range(0, 16384)", "dsl.effect-law-domain"),
        ("range(0, 2)", "range(2, 0)", "dsl.effect-law-domain"),
        (
            "[[0, 8], range(0, 2)]",
            "[[true], [1]]",
            "dsl.effect-law-domain",
        ),
        ("using state", "using observed", "dsl.effect-law-handler"),
        ("using state", "using absent", "dsl.effect-law-definition"),
        ("== expected", "== state", "dsl.effect-law-signature"),
        (
            "check law held.read_after_set",
            "check law held.other",
            "dsl.unknown-effect-law",
        ),
    ] {
        let errors = elaborate(&STATEFUL.replace(before, after)).unwrap_err();
        assert_eq!(errors[0].code.as_ref(), code, "{errors:?}");
    }
}

#[test]
fn law_checks_can_use_a_stack_and_a_nullary_observation() {
    let expanded = elaborate(
        r"
effect dial.read(): Integer
outer = handler(dial, read=fn() => resume(7))
inner = handler(dial, read=fn() => resume(3))
stack = compose_handlers(outer, inner)
outer_read = fn() => mask(dial, perform dial.read())
expected = fn() => 7
effect law dial.outer_read = outer_read == expected
check law dial.outer_read using stack over []
",
    )
    .unwrap();
    assert_eq!(expanded.law_checks[0].cases, 1);
}

#[test]
fn scene_bank_targets_require_a_mapping_and_bound_every_lookup_output() {
    let score = r#"
voice lead on keys = "c4"
loop 'First' voices [lead]
loop 'Second' voices [lead]
input controls : midi 'Virtual'
choose(cc: Integer) = if cc < 64 then 0 else 1
route controls cc 21 -> scene ['First', 'Second'] using choose
"#;
    assert!(elaborate(score).is_ok());
    for (before, after, code) in [
        (
            "scene ['First', 'Second'] using choose",
            "scene ['First', 'Second']",
            "dsl.midi-mapping-route",
        ),
        ("then 0 else 1", "then 0 else 2", "dsl.midi-scene-bank"),
        ("'Second']", "'Missing']", "dsl.midi-scene-bank"),
    ] {
        let errors = elaborate(&score.replace(before, after)).unwrap_err();
        assert_eq!(errors[0].code.as_ref(), code, "{errors:?}");
    }
}
