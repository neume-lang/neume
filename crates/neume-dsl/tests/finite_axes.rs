//! Finite score values and their realization through the normal pattern path.

use neume_dsl::{DslType, ElaboratedProgramCodec, compile, parse, schedule, unparse};
use neume_package::{PackageRegistry, PackageValue, RegistryId, RegistrySnapshot};

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.neume.finite-axes").unwrap()).snapshot()
}

fn compiled_value(source: &str, name: &str) -> PackageValue {
    compile(source, &registry())
        .unwrap()
        .definitions
        .into_iter()
        .find(|(key, _)| key == name)
        .unwrap()
        .1
        .value
        .unwrap()
}

#[test]
fn mapped_pulses_and_degrees_schedule_like_the_written_rast_patterns() {
    let source = include_str!("../../../examples/small/structure/indexed_tuning.neu");
    let parsed = parse(source).unwrap();
    let actual = schedule(&parsed).unwrap();
    assert_eq!(actual.tuning.as_deref(), Some("maqam_24edo"));
    let written = parse(concat!(
        "@bpm 84\n@root 'C4'\n@scale 'rast'\n@tuning 'maqam_24edo'\n",
        "voice lead on default = \"^1 ~ ^3 ~ ^5 ~ ^3 ~\"\n",
        "voice reply on default = \"~ ^1 ~ ^4 ~ ^8 ~ ^4\"\n",
    ))
    .unwrap();
    assert_eq!(actual.voices, schedule(&written).unwrap().voices);
    assert_eq!(parsed, parse(&unparse(&parsed)).unwrap());
    let expanded = compile(source, &registry()).unwrap();
    let encoded = ElaboratedProgramCodec::encode(&expanded).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&encoded).unwrap(), expanded);
}

#[test]
fn tabulation_and_lookup_use_axis_order_and_checked_index_values() {
    let source = concat!(
        "Pulse = axis(:last, :first, :middle)\n",
        "nth(p: Index[Pulse]) = ordinal(p) + 1\n",
        "offsets = tabulate(Pulse, nth)\n",
        "image = index_map(Pulse, Pulse, :middle, Pulse.last, :first)\n",
        "rotate(first: Index[Pulse]) = index_map(Pulse, Pulse, first, :last, :middle)\n",
        "prepared = rotate(index(Pulse, :middle))\n",
        "picked = offsets[image[Pulse.last]]\n",
        "selected = offsets[prepared[Pulse.last]]\n",
        "label_order = Pulse.last < Pulse.first\n",
        "anonymous = tabulate(Pulse, fn (p) => ordinal(p) * 2)\n",
        "rests = tabulate(Pulse, fn (p) => if p == Pulse.first then 5 else 0)\n",
    );
    assert_eq!(compiled_value(source, "picked"), PackageValue::Integer(3));
    assert_eq!(compiled_value(source, "selected"), PackageValue::Integer(3));
    assert_eq!(
        compiled_value(source, "rests"),
        PackageValue::List([0, 5, 0].into_iter().map(PackageValue::Integer).collect())
    );
    assert_eq!(
        compiled_value(source, "label_order"),
        PackageValue::Bool(true)
    );
    assert_eq!(
        compiled_value(source, "anonymous"),
        PackageValue::List([0, 2, 4].into_iter().map(PackageValue::Integer).collect())
    );
}

#[test]
fn dependent_families_refine_entry_types_and_reindex_with_known_maps() {
    let source = concat!(
        "Slot = axis(:motif, :copies)\n",
        "Use = axis(:this, :again)\n",
        "parts : FamilyBy[Slot, {copies: Integer, motif: Pattern}]\n",
        "parts = family(Slot, \"60 62\", 3)\n",
        "turn = index_map(Use, Slot, :copies, :motif)\n",
        "order = reindex(parts, turn)\n",
        "count = order[Use.this]\n",
        "voice lead on default = order[Use.again]\n",
    );
    let typed = compile(source, &registry()).unwrap();
    let (_, table) = typed
        .definitions
        .iter()
        .find(|(name, _)| name == "order")
        .unwrap();
    assert!(
        matches!(&table.ty, DslType::FamilyBy { slots, .. } if slots["this"] == DslType::Integer && slots["again"] == DslType::Pattern)
    );
    assert_eq!(compiled_value(source, "count"), PackageValue::Integer(3));
    let literal = parse("voice lead on default = \"60 62\"\n").unwrap();
    assert_eq!(
        schedule(&parse(source).unwrap()).unwrap().voices,
        schedule(&literal).unwrap().voices
    );

    let dynamic = format!("{source}dynamic(i: Index[Use]) = order[i]\n");
    assert_eq!(
        &*compile(&dynamic, &registry()).unwrap_err()[0].code,
        "dsl.family-index-static"
    );
}

#[test]
fn invalid_sizes_labels_and_nominal_axis_mismatches_are_diagnosed() {
    let prefix =
        "Pulse = axis(:one, :two)\nOther = axis(:one, :two)\nsteps = family(Pulse, 1, 2)\n";
    for (source, code) in [
        ("duplicate = axis(:one, :one)", "dsl.finite-axis"),
        ("empty = axis()", "dsl.finite-axis"),
        ("short = family(Pulse, 1)", "dsl.finite-axis"),
        (
            "off = index_map(Pulse, Other, :one, :missing)",
            "dsl.finite-axis",
        ),
        ("wrong = steps[Other.one]", "dsl.index-axis"),
        ("wrong = steps[0]", "dsl.index-axis"),
        (
            "wrong = index_map(Pulse, Other, Pulse.one, Other.two)",
            "dsl.index-axis",
        ),
        (
            "wrong = reindex(steps, index_map(Pulse, Other, :two, :one))",
            "dsl.index-axis",
        ),
        ("wrong = Pulse.one == Other.one", "dsl.index-axis"),
    ] {
        let full = format!("{prefix}{source}\n");
        assert_eq!(
            &*compile(&full, &registry()).unwrap_err()[0].code,
            code,
            "{source}"
        );
    }
}

#[test]
fn nested_tables_have_a_finite_size_budget() {
    let points = (0..128)
        .map(|n| format!(":p{n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        "Cells = axis({points})\nrow = tabulate(Cells, fn (i) => ordinal(i))\nlarge = tabulate(Cells, fn (i) => row)\n"
    );
    assert_eq!(
        &*compile(&source, &registry()).unwrap_err()[0].code,
        "dsl.family-budget"
    );
}
