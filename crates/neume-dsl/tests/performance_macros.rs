//! Shared typed gesture state, interval structure, and binding checks.

use neume_dsl::{
    CompileDiagnostic, Compiler, ElaboratedProgramCodec, ExpandedProgram, parse, schedule,
};
use neume_package::{PackageRegistry, RegistryId};

const PATCH: &str = include_str!("../../../examples/small/performance/call_and_weave.neu");

fn elaborate(source: &str) -> Result<ExpandedProgram, Vec<CompileDiagnostic>> {
    let registry =
        PackageRegistry::new(RegistryId::new("test.performance-macros").unwrap()).snapshot();
    Compiler::new(&registry).elaborate(&parse(source).unwrap())
}

#[test]
fn the_gestures_share_contour_and_effect_state() {
    let program = parse(PATCH).unwrap();
    let score = schedule(&program).unwrap();
    let weave = &score.performance_macros["weave"];
    assert_eq!(weave.state_count, 4);
    assert_eq!(weave.lanes, ["feedback", "response", "texture", "wet"]);
    assert_eq!(weave.step("reply", 0, 127), Some((2, &[67, 1, 0, 96][..])));
    assert_eq!(
        weave.step("density", 2, 127),
        Some((3, &[28, 2, 1, 66][..]))
    );
    assert_eq!(weave.step("density", 3, 64), Some((3, &[28, 2, 1, 66][..])));
    assert_eq!(weave.step("reply", 3, 0), Some((1, &[44, 0, 1, 32][..])));

    let lifted = score.voices["lifted_answer"].events();
    let tucked = score.voices["tucked_answer"].events();
    assert_eq!(lifted.len(), 3);
    assert_eq!(tucked.len(), lifted.len());
    assert!(
        lifted
            .iter()
            .zip(tucked)
            .all(|(left, right)| left.pitch() == right.pitch())
    );
    assert!(tucked[2].start_tick() > lifted[2].start_tick());
    let lowered = schedule(&parse(&PATCH.replace("@root 'D4'", "@root 'C4'")).unwrap()).unwrap();
    assert_ne!(
        score.voices["lifted_answer"],
        lowered.voices["lifted_answer"]
    );
    assert_eq!(weave, &lowered.performance_macros["weave"]);

    let expanded = elaborate(PATCH).unwrap();
    let bytes = ElaboratedProgramCodec::encode(&expanded).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&bytes).unwrap(), expanded);
    let formatted = neume_dsl::unparse(&program);
    let round_trip = schedule(&parse(&formatted).unwrap()).unwrap();
    assert_eq!(round_trip.performance_macros, score.performance_macros);
    assert_eq!(round_trip.voices, score.voices);
}

#[test]
fn rejects_invalid_physical_bindings_and_finite_transitions() {
    for (before, after, finding) in [
        (
            "cc 22 -> :reply",
            "cc 21 -> :reply",
            "matches more than one gesture",
        ),
        (
            "cc 22 -> :reply",
            "cc 128 -> :reply",
            "gesture inputs need a CC",
        ),
        (
            "cc 22 -> :reply",
            "cc 22 -> :wrong",
            "one input for each gesture",
        ),
        (
            "wet -> echoes.'mix'",
            "noise -> echoes.'mix'",
            "one destination for each lane",
        ),
        (
            "'Call', 'Lift', 'Tuck'",
            "'Call', 'Lift'",
            "can select slot 2",
        ),
        (
            "then 28 else",
            "then 128 else",
            "lane `feedback` needs an Integer",
        ),
        (
            ", {dense=true, lift=true}]",
            "]",
            "next state is outside the declared domain",
        ),
    ] {
        let source = PATCH.replace(before, after);
        let errors = elaborate(&source).unwrap_err();
        assert!(
            errors.iter().any(|error| error.message.contains(finding)),
            "{finding}: {errors:?}"
        );
    }
}

#[test]
fn a_stateless_macro_can_take_its_step_from_a_typed_module() {
    let source = "
signature Control where
    step : Function[<turn>, Integer, {level: Integer}]
module Fade : Control where
    step(gesture: <turn>, input: Integer) = {level=input}
macro gain using Fade.step
input knobs : midi 'virtual'
route knobs -> macro gain where
    cc 19 channel 2 -> :turn
    level -> keys.'gain'
";
    let score = schedule(&parse(source).unwrap()).unwrap();
    let gain = &score.performance_macros["gain"];
    assert_eq!(gain.state_count, 1);
    assert_eq!(gain.step("turn", 0, 93), Some((0, &[93][..])));
}

#[test]
fn one_downbeat_phrase_prepares_for_cv_and_midi() {
    use neume_dsl::Stmt;

    let cv_source = include_str!("../../../examples/small/performance/downbeat_reply.neu");
    let midi_source = cv_source
        .replace(
            "route audio ->",
            "input knob : midi 'Virtual Knob'\nroute knob ->",
        )
        .replace("cv 5 from -0.1 to 0.1", "cc 22");
    let cv = parse(cv_source).unwrap();
    let midi = parse(&midi_source).unwrap();
    let cv_control = cv
        .statements
        .iter()
        .find_map(|statement| match statement {
            Stmt::PerformanceRouteDecl { controls, .. } => Some(&controls[0]),
            _ => None,
        })
        .unwrap();
    assert!(cv_control.on_downbeat());
    let measured = cv_control.cv.unwrap();
    assert_eq!(measured.measure(-0.12), Some(0));
    assert_eq!(measured.measure(0.0), Some(64));
    assert_eq!(measured.measure(0.12), Some(127));
    assert_eq!(measured.measure(f32::NAN), None);
    assert_eq!(
        neume_dsl::ast::PerformanceCv {
            low: 0.1,
            high: -0.1,
            ..measured
        }
        .measure(0.12),
        Some(0)
    );

    let cv_score = schedule(&cv).unwrap();
    let midi_score = schedule(&midi).unwrap();
    assert_eq!(cv_score.performance_macros, midi_score.performance_macros);
    assert_eq!(cv_score.voices, midi_score.voices);
    let table = &cv_score.performance_macros["answer"];
    assert_eq!(table.step("reply", 0, 0), Some((0, &[0, 29][..])));
    assert_eq!(table.step("reply", 0, 127), Some((1, &[1, 84][..])));
    assert_eq!(table.step("reply", 1, 64), Some((1, &[1, 84][..])));

    for program in [&cv, &midi] {
        let source = neume_dsl::unparse(program);
        assert_eq!(neume_dsl::unparse(&parse(&source).unwrap()), source);
        assert!(source.contains("-> :reply on downbeat"));
    }
    let invalid = cv_source.replace("from -0.1 to 0.1", "from 0.1 to 0.1");
    assert!(
        elaborate(&invalid)
            .unwrap_err()
            .iter()
            .any(|d| d.message.contains("distinct calibration"))
    );
}
