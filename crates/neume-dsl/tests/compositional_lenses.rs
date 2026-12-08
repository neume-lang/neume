//! First-class lenses and musical law checks through the typed score boundary.

use neume_dsl::{
    CompileDiagnostic, Compiler, ElaboratedProgramCodec, ExpandedProgram, PackageValue, parse,
    schedule,
};
use neume_package::{PackageRegistry, RegistryId};

const RAST: &str = include_str!("../../../examples/small/performance/lens_call_and_weave.neu");
const YAMAN: &str = include_str!("../../../examples/small/performance/yaman_lens_response.neu");

fn elaborate(source: &str) -> Result<ExpandedProgram, Vec<CompileDiagnostic>> {
    let registry = PackageRegistry::new(RegistryId::new("test.lenses").unwrap()).snapshot();
    Compiler::new(&registry).elaborate(&parse(source).expect("source parses"))
}

#[test]
fn stores_and_passes_an_open_record_lens() {
    let source = "
focus : Lens[{pitch: Integer | rest}, Integer]
focus = field_lens(:pitch)
choose(lens_value: Lens[{pitch: Integer | row}, Integer], data: {pitch: Integer | row}) = over(lens_value, data, fn(pitch) => pitch + 2)
settings = {focus=focus, data={pitch=3, pulses=7}}
after = choose(settings.focus, settings.data)
pitch = after.pitch
pulses = after.pulses
check lens focus over [[{pitch=3, pulses=7}], [1, 3, 5]]
";
    let compiled = elaborate(source).unwrap();
    assert_eq!(compiled.lens_checks[0].cases, 13);
    for (name, expected) in [("pitch", 5), ("pulses", 7)] {
        let (_, core) = compiled
            .definitions
            .iter()
            .find(|(key, _)| key == name)
            .unwrap();
        assert_eq!(core.value, Some(PackageValue::Integer(expected)));
    }
    let bytes = ElaboratedProgramCodec::encode(&compiled).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&bytes).unwrap(), compiled);
}

#[test]
fn checks_each_law_and_reports_a_counterexample() {
    for (setter, law) in [
        ("{pitch=replacement, extra=0}", "GetPut"),
        (
            "if replacement == whole.pitch then whole else {pitch=whole.pitch, extra=whole.extra}",
            "PutGet",
        ),
        (
            "if replacement == whole.pitch then whole else {pitch=replacement, extra=whole.extra + 1}",
            "PutPut",
        ),
    ] {
        let source = format!(
            "
read(whole: {{pitch: Integer, extra: Integer}}) = whole.pitch
write(whole: {{pitch: Integer, extra: Integer}}, replacement: Integer) = {setter}
focus = lens(read, write)
check lens focus over [[{{pitch=1, extra=7}}], [1, 2]]
"
        );
        let errors = elaborate(&source).unwrap_err();
        assert!(
            errors.iter().any(|error| {
                error.code.as_ref() == "dsl.lens-law-violation" && error.message.contains(law)
            }),
            "{errors:?}"
        );
    }
}

#[test]
fn authored_lens_can_focus_an_interval_relative_to_its_anchor() {
    let source = "
distance(phrase: {anchor: Integer, landing: Integer}) = phrase.landing - phrase.anchor
place(phrase: {anchor: Integer, landing: Integer}, steps: Integer) = update(phrase, landing=phrase.anchor + steps)
arrival = lens(distance, place)
check lens arrival over [[{anchor=2, landing=3}, {anchor=4, landing=2}], [-2, 0, 2]]
phrase = set(arrival, {anchor=5, landing=4}, 2)
landing = phrase.landing
";
    let compiled = elaborate(source).unwrap();
    assert_eq!(compiled.lens_checks[0].cases, 26);
    assert_eq!(
        compiled
            .definitions
            .iter()
            .find(|(name, _)| name == "landing")
            .unwrap()
            .1
            .value,
        Some(PackageValue::Integer(7)),
    );
}

#[test]
fn checked_examples_compose_pitch_and_time_into_live_outputs() {
    let program = parse(RAST).unwrap();
    let score = schedule(&program).unwrap();
    let macro_table = &score.performance_macros["weave"];
    assert_eq!(
        macro_table.step("reply", 0, 127),
        Some((2, &[67, 1, 0, 96][..]))
    );
    assert_eq!(
        macro_table.step("density", 2, 127),
        Some((3, &[28, 2, 1, 66][..]))
    );
    let raised = score.voices["lifted_answer"].events();
    let tucked = score.voices["tucked_answer"].events();
    assert_eq!(raised.len(), tucked.len());
    assert!(
        raised
            .iter()
            .zip(tucked)
            .all(|(left, right)| left.pitch() == right.pitch())
    );
    assert!(tucked[2].start_tick() > raised[2].start_tick());

    let formatted = neume_dsl::unparse(&program);
    assert_eq!(
        elaborate(RAST).unwrap().canonical(),
        elaborate(&formatted).unwrap().canonical()
    );

    let score = schedule(&parse(YAMAN).unwrap()).unwrap();
    let macro_table = &score.performance_macros["response"];
    assert_eq!(macro_table.step("landing", 0, 127), Some((1, &[1, 25][..])));
    assert_eq!(macro_table.step("breath", 1, 127), Some((3, &[3, 52][..])));
    assert_ne!(
        score.voices["home_note"].events()[2].pitch(),
        score.voices["open_note"].events()[2].pitch(),
    );
    assert!(
        score.voices["late_note"].events()[2].start_tick()
            > score.voices["home_note"].events()[2].start_tick()
    );
    for source in [RAST, YAMAN] {
        assert_eq!(elaborate(source).unwrap().lens_checks.len(), 4);
    }
}

#[test]
fn rejects_incompatible_lenses_and_empty_domains() {
    let wrong = "
from = field_lens({field=1}, :field)
to = field_lens({field={inner=2}}, :field)
bad = compose_lenses(from, to)
";
    assert_eq!(elaborate(wrong).unwrap_err()[0].code.as_ref(), "dsl.lens");
    let empty = "
focus = field_lens({pitch=1}, :pitch)
check lens focus over [[{pitch=1}], []]
";
    assert_eq!(elaborate(empty).unwrap_err()[0].code.as_ref(), "dsl.lens");
}

#[test]
fn rejects_the_cartesian_law_budget_before_reduction() {
    let replacements = (0..128)
        .map(|value| value.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        "focus = field_lens({{pitch=1}}, :pitch)\ncheck lens focus over [[{{pitch=1}}], [{replacements}]]\n"
    );
    let errors = elaborate(&source).unwrap_err();
    assert_eq!(errors[0].code.as_ref(), "dsl.lens");
    assert!(errors[0].message.contains("comparison budget"));
}
