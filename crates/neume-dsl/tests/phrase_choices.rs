//! Higher-order values and tagged choices at the score boundary.

use neume_dsl::{DslType, ElaboratedProgramCodec, compile, parse, schedule, unparse};
use neume_package::{PackageRegistry, PackageValue, RegistryId, RegistrySnapshot};

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.neume.phrase-choices").unwrap()).snapshot()
}

#[test]
fn captured_transforms_and_extensible_choices_prepare_the_written_notes() {
    let source = include_str!("../../../examples/small/structure/phrase_choices.neu");
    let program = parse(source).unwrap();
    let actual = schedule(&program).unwrap();
    let authored = parse(concat!(
        "@bpm 116\n",
        "voice lead on default = \"60 62\" >> \"67 69\" >> \"67 69\"\n",
        "voice low on default = \"48 50\"\n",
    ))
    .unwrap();
    assert_eq!(actual.voices, schedule(&authored).unwrap().voices);
    let formatted = unparse(&program);
    assert_eq!(program, parse(&formatted).unwrap());
    let compiled = compile(source, &registry()).unwrap();
    let encoded = ElaboratedProgramCodec::encode(&compiled).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&encoded).unwrap(), compiled);
}

#[test]
fn functions_are_storable_and_keep_the_scope_where_they_were_made() {
    let source = concat!(
        "x = 99\n",
        "f(n: Integer) = n + 100\n",
        "factory(x: Integer) = let saved = x in fn (n: Integer) => saved + n\n",
        "invoke(f: Function[Integer, Integer]) = f(3)\n",
        "options = {lift=factory(8)}\n",
        "forty = invoke(fn (n) => n + 37)\n",
        "eleven = options.lift(3)\n",
        "five = (fn (x: Integer) => (fn (y: Integer) => x + y)(2))(3)\n",
        "four = let (x, (_, y)) = (1, (2, 3)) in x + y\n",
    );
    let compiled = compile(source, &registry()).unwrap();
    for (name, expected) in [("forty", 40), ("eleven", 11), ("five", 5), ("four", 4)] {
        assert_eq!(
            compiled
                .definitions
                .iter()
                .find(|(key, _)| key == name)
                .unwrap()
                .1
                .value,
            Some(PackageValue::Integer(expected))
        );
    }
}

#[test]
fn typed_calls_work_inline_in_a_voice_and_a_pipe() {
    let program = parse(concat!(
        "lift(n: Integer) = fn (phrase: Pattern) => phrase |> transpose(n)\n",
        "steps(n: Integer) = transpose(n)\n",
        "palette = {lift=lift(4)}\n",
        "voice lead on default = lift(7)(\"60\")\n",
        "voice middle on default = palette.lift(\"60\")\n",
        "voice low on default = \"60\" |> steps(-12)\n",
    ))
    .unwrap();
    let expected = parse(concat!(
        "voice lead on default = \"67\"\n",
        "voice middle on default = \"64\"\n",
        "voice low on default = \"48\"\n",
    ))
    .unwrap();
    assert_eq!(
        schedule(&program).unwrap().voices,
        schedule(&expected).unwrap().voices
    );
    let inline =
        parse("voice lead on default = (fn (p: Pattern) => p |> transpose(7))(\"60\")\n").unwrap();
    assert_eq!(
        schedule(&inline).unwrap().voices["lead"],
        schedule(&expected).unwrap().voices["lead"]
    );

    let draft = "keep(p: Pattern) = p\nvoice lead on default = keep(?draft)\n";
    let expanded = compile(draft, &registry()).unwrap();
    assert_eq!(expanded.holes.len(), 1);
    assert_eq!(expanded.holes[0].expected, DslType::Pattern);
}

#[test]
fn score_reduction_limits_expanding_patterns() {
    let mut source = "double(p: Pattern) = p >> p\na0 : Pattern\na0 = \"60\"\n".to_owned();
    for index in 1..14 {
        use std::fmt::Write as _;
        writeln!(source, "a{index} = double(a{})", index - 1).unwrap();
    }
    assert_eq!(
        &*compile(&source, &registry()).unwrap_err()[0].code,
        "dsl.score-term-budget"
    );
}

#[test]
fn variant_handlers_can_delegate_new_alternatives_to_a_function() {
    let source = concat!(
        "extra_value(v: <echo: Integer>) = match v with\n    :echo(n) -> n\n",
        "dispatch(take: <straight | extra>, handle: Function[<| extra>, Integer]) = match take with\n",
        "    :straight -> 0\n",
        "    other -> handle(other)\n",
        "answer = dispatch(variant :echo(7), extra_value)\n",
    );
    let result = compile(source, &registry()).unwrap();
    assert_eq!(
        result.definitions.last().unwrap().1.value,
        Some(PackageValue::Integer(7))
    );
    let wrong = source.replace(":echo(7)", ":unhandled(7)");
    assert_eq!(
        &*compile(&wrong, &registry()).unwrap_err()[0].code,
        "dsl.call-type-mismatch"
    );
}

#[test]
fn open_variants_instantiate_extra_labels_and_require_a_fallback() {
    let source = concat!(
        "keep(value: <plain, transpose: Integer | rest>) = value\n",
        "a = keep(variant :reverse)\n",
        "b = keep(variant :stretch(2))\n",
        "count(value: <plain, transpose: Integer>) = match value with\n",
        "    :plain -> 0\n",
        "    :transpose(n) if n > 0 -> n\n",
        "    :transpose(_) -> 0\n",
        "four = count(variant :transpose(4))\n",
    );
    let registry = registry();
    let checked = compile(source, &registry).unwrap();
    let a = &checked.definitions[1].1.ty;
    let b = &checked.definitions[2].1.ty;
    assert!(
        matches!(a, DslType::Variant { alternatives, tail: None } if alternatives.contains_key("reverse"))
    );
    assert!(
        matches!(b, DslType::Variant { alternatives, tail: None } if alternatives["stretch"] == DslType::Integer)
    );
    assert_eq!(
        checked.definitions.last().unwrap().1.value,
        Some(PackageValue::Integer(4))
    );

    let closed = "bad(value: <plain, transpose: Integer>) = match value with\n    :plain -> 0\n";
    assert_eq!(
        &*compile(closed, &registry).unwrap_err()[0].code,
        "dsl.variant-coverage"
    );
    let open = "bad(value: <plain | r>) = match value with\n    :plain -> 0\n";
    assert_eq!(
        &*compile(open, &registry).unwrap_err()[0].code,
        "dsl.open-variant-match"
    );
    let wrong = format!("{source}bad = count(variant :transpose('fifth'))\n");
    assert_eq!(
        &*compile(&wrong, &registry).unwrap_err()[0].code,
        "dsl.variant-payload"
    );
    let duplicate = "bad = let {a=x, b=x} = {a=2, b=3} in x\n";
    assert_eq!(
        &*compile(duplicate, &registry).unwrap_err()[0].code,
        "dsl.duplicate-binder"
    );
}
