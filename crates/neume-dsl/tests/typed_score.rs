//! Source, draft and specialization behavior at the preparation boundary.

use neume_dsl::{
    DslType, ElaboratedProgramCodec, ScheduleError, compile, parse, schedule, unparse,
};
use neume_package::{PackageRegistry, PackageValue, RegistryId, RegistrySnapshot};

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.neume.typed-score").unwrap()).snapshot()
}

#[test]
fn module_and_row_values_select_notes_before_playback() {
    let source = include_str!("../../../examples/small/structure/typed_variations.neu");
    let program = parse(source).unwrap();
    let expanded = compile(source, &registry()).unwrap();
    let lookup = |name| {
        expanded
            .definitions
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
            .unwrap()
    };
    assert_eq!(
        lookup("Tonight.copies").value,
        Some(PackageValue::Integer(4))
    );
    assert_eq!(lookup("enter").value, Some(PackageValue::Integer(4)));
    assert!(
        lookup("with_notes")
            .ty
            .to_string()
            .contains("label: String")
    );
    assert_eq!(
        ElaboratedProgramCodec::decode(&ElaboratedProgramCodec::encode(&expanded).unwrap())
            .unwrap(),
        expanded
    );
    let ready = schedule(&program).unwrap();
    let spelled_out = parse(concat!(
        "voice lead on default = \"60 62\" >> \"62 64\" >> \"64 66\" >> \"66 68\"\n",
        "voice second on default = \"53\" >> \"55\" >> \"57\" >> \"59\"\n",
    ))
    .unwrap();
    assert_eq!(ready.voices, schedule(&spelled_out).unwrap().voices);
    assert_eq!(
        ready.voices,
        schedule(&parse(&unparse(&program)).unwrap())
            .unwrap()
            .voices
    );
}

#[test]
fn holes_have_goals_and_cannot_be_prepared_or_exported() {
    let source = include_str!("../../../examples/drafts/typed-holes.neu");
    let program = parse(source).unwrap();
    let expanded = compile(source, &registry()).unwrap();
    assert_eq!(expanded.holes.len(), 2);
    let count = &expanded.holes[0];
    assert_eq!(
        (&*count.name, &count.expected),
        ("count", &DslType::Integer)
    );
    assert_eq!(count.bindings["suggested"], DslType::Integer);
    assert_eq!(expanded.holes[1].expected, DslType::Pattern);
    assert!(ElaboratedProgramCodec::encode(&expanded).is_err());
    assert!(matches!(
        schedule(&program),
        Err(ScheduleError::Elaboration { .. })
    ));
    let filled = source
        .replace("?count", "suggested")
        .replace("?motif", "\"60\"");
    assert_eq!(
        schedule(&parse(&filled).unwrap()).unwrap().voices["lead"].len(),
        1
    );
}

#[test]
fn call_and_record_positions_infer_hole_types_and_conflicts_are_diagnosed() {
    let source = "take(row: {copies: Integer | r}) = row.copies\nanswer = take({copies=?copies, label='lead'})\n";
    assert_eq!(
        compile(source, &registry()).unwrap().holes[0].expected,
        DslType::Integer
    );
    let invalid = source.replace("?copies", "(?copies: String)");
    assert_eq!(
        &*compile(&invalid, &registry()).unwrap_err()[0].code,
        "dsl.hole-type"
    );
    assert_eq!(
        &*compile("x = ?unknown\n", &registry()).unwrap_err()[0].code,
        "dsl.hole-needs-type"
    );
}

#[test]
fn rows_specialize_per_call_and_shared_tails_must_agree() {
    let source = concat!(
        "keep(row: {copies: Integer | r}) = row\n",
        "a = keep({copies=2, label='intro'})\n",
        "b = keep({copies=4, group=:bridge})\n",
        "pair(x: {copies: Integer | r}, y: {copies: Integer | r}) = x\n",
    );
    let registry = registry();
    let typed = compile(source, &registry).unwrap();
    assert_ne!(typed.definitions[1].1.ty, typed.definitions[2].1.ty);
    let mismatched = format!("{source}bad = pair(a, b)\n");
    let errors = compile(&mismatched, &registry).unwrap_err();
    assert!(errors[0].message.contains("must be the same"));
    let missing = format!("{source}bad = keep({{label='intro'}})\n");
    assert!(
        compile(&missing, &registry).unwrap_err()[0]
            .message
            .contains("missing record field")
    );
    assert_eq!(
        &*compile("get(row: {a: Integer | r}) = row.b\n", &registry).unwrap_err()[0].code,
        "dsl.record-field"
    );
    let unchecked = "keep(row: {copies: Integer | r}) = row\nbad(value) = keep({copies=value})\n";
    assert_eq!(
        &*compile(unchecked, &registry).unwrap_err()[0].code,
        "dsl.call-type-mismatch"
    );
    let changing = "bad(row: {copies: Integer | r}) = update(row, copies='no')\n";
    assert_eq!(
        &*compile(changing, &registry).unwrap_err()[0].code,
        "dsl.record-update-type"
    );
}

#[test]
fn modules_hide_private_values_and_check_unapplied_functors() {
    let source = include_str!("../../../examples/small/structure/typed_variations.neu");
    let registry = registry();
    let private = format!("{source}bad = Rehearsal.short_set\n");
    assert_eq!(
        &*compile(&private, &registry).unwrap_err()[0].code,
        "dsl.module-member"
    );
    let unapplied = concat!(
        "signature Style where\n    n : Integer\n",
        "module Broken(S : Style) : Style where\n    n = S.secret\n",
    );
    assert_eq!(
        &*compile(unapplied, &registry).unwrap_err()[0].code,
        "dsl.module-member"
    );
    let missing = concat!(
        "signature Style where\n    n : Integer\n",
        "signature Wrong where\n    x : Integer\n",
        "module Other : Wrong where\n    x = 3\n",
        "module F(S : Style) : Style where\n    n = S.n\n",
        "module Example = F(Other)\n",
    );
    let errors = compile(missing, &registry).unwrap_err();
    assert_eq!(&*errors[0].code, "dsl.module-signature-mismatch");
    assert!(errors[0].message.contains("parameter `S`"));
}

#[test]
fn score_goals_include_earlier_fragments_and_selector_counts() {
    let source =
        "let phrase = \"60 62\"\nvoice take on default = ?opening |> scan(?count, transpose(2))\n";
    let expanded = compile(source, &registry()).unwrap();
    assert_eq!(expanded.holes[0].expected, DslType::Pattern);
    assert_eq!(expanded.holes[0].bindings["phrase"], DslType::Pattern);
    assert_eq!(expanded.holes[1].expected, DslType::Integer);
}
