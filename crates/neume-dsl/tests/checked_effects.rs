//! Checked effects from source through score and MIDI preparation.

use neume_dsl::{ElaboratedProgramCodec, compile, parse, schedule};
use neume_package::{PackageRegistry, RegistryId};

const DELAY: &str = include_str!("../../../examples/small/effects/checked_delay.neu");

fn diagnostic(source: &str, code: &str) {
    let registry = PackageRegistry::new(RegistryId::new("test.checked-effects").unwrap());
    let errors = compile(source, &registry.snapshot()).unwrap_err();
    assert!(
        errors.iter().any(|error| error.code.as_ref() == code),
        "{errors:#?}"
    );
}

#[test]
fn playable_source_prepares_all_controller_values_and_round_trips() {
    let program = parse(DELAY).unwrap();
    let scheduled = schedule(&program).unwrap();
    assert!(scheduled.voices.contains_key("pulse"));
    let table = scheduled.midi_cc_maps["delay_cc"];
    assert_eq!(table, std::array::from_fn(|input| (input as u8).min(95)));
    let reparsed = parse(&neume_dsl::unparse::unparse(&program)).unwrap();
    assert_eq!(
        schedule(&reparsed).unwrap().midi_cc_maps,
        scheduled.midi_cc_maps
    );

    let registry = PackageRegistry::new(RegistryId::new("test.checked-effects").unwrap());
    let expanded = compile(DELAY, &registry.snapshot()).unwrap();
    let portable = ElaboratedProgramCodec::encode(&expanded).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&portable).unwrap(), expanded);
}

#[test]
fn handlers_restore_deep_scope_and_forward_requests_outward() {
    let source = r"
effect knob.read(): Integer
effect shape.adjust(Integer): Integer
needs : Function[Integer, Integer] !{shape}
needs(v) = perform shape.adjust(v) + perform shape.adjust(v)
map(cc: Integer) = handle(knob, handle(shape, needs(2), adjust=fn(v) => perform knob.read() + v), read=fn() => if cc > 60 then 60 else cc)
route keys cc 9 -> delay.'feedback' using map
shadow(cc: Integer) = handle(knob, handle(knob, perform knob.read() + perform knob.read(), read=fn() => perform knob.read() + 1), read=fn() => if cc > 60 then 60 else cc)
route keys cc 10 -> delay.'feedback' using shadow
";
    let maps = schedule(&parse(source).unwrap()).unwrap().midi_cc_maps;
    assert_eq!(maps["map"][22], 48);
    assert_eq!(maps["map"][127], 124);
    assert_eq!(maps["shadow"][22], 46);
    assert_eq!(maps["shadow"][127], 122);
}

#[test]
fn one_instance_can_group_operations_and_reuse_a_named_clause() {
    let source = r"
effect tone.up(Integer): Integer
effect tone.down(Integer): Integer
effect alternate.up(Integer): Integer
raise(n: Integer) = n + 1
shade(n: Integer) = perform tone.down(perform tone.up(n))
map(cc: Integer) = handle(tone, shade(cc), up=raise, down=fn(n) => n - 1)
route keys cc 11 -> delay.'feedback' using map
";
    let maps = schedule(&parse(source).unwrap()).unwrap().midi_cc_maps;
    assert_eq!(maps["map"], std::array::from_fn(|input| input as u8));
}

#[test]
fn handled_operations_can_supply_transpose_intervals_and_patterns() {
    let source = r#"
effect arrange.interval(Integer): Integer
shaped(n: Integer) = "C4 E4" |> transpose(perform arrange.interval(n))
voice riff on keys = handle(arrange, shaped(2), interval=fn(n) => n)
on cue 'up' : handle(arrange, shaped(2), interval=fn(n) => n)
"#;
    let actual = schedule(&parse(source).unwrap()).unwrap();
    let expected = schedule(&parse("voice riff on keys = \"C4 E4\" |> transpose(2)\non cue 'up' : \"C4 E4\" |> transpose(2)\n").unwrap()).unwrap();
    assert_eq!(actual.voices, expected.voices);
    assert_eq!(actual.cues, expected.cues);
}

#[test]
fn checks_operations_coverage_and_rows_before_playback() {
    for (body, code) in [
        (
            "play(n: Integer) = perform palette.paint()",
            "dsl.effect-operation-arity",
        ),
        (
            "play(n: Integer) = perform palette.paint(true)",
            "dsl.effect-argument-type",
        ),
        (
            "play(n: Integer) = perform palette.tone(n)",
            "dsl.unknown-effect-operation",
        ),
        (
            "play(n: Integer) = handle(palette, n)",
            "dsl.missing-handler-clause",
        ),
        (
            "play(n: Integer) = handle(palette, n, paint=fn(x: Bool) => 1)",
            "dsl.handler-clause-type",
        ),
        (
            "play(n: Integer) = handle(palette, n, paint=fn(x) => true)",
            "dsl.handler-clause-type",
        ),
        (
            "play(n: Integer) = handle(palette, n, paint=fn(x) => x, paint=fn(x) => x)",
            "dsl.duplicate-handler-clause",
        ),
        (
            "play(n: Integer) = handle(palette, n, wash=fn(x) => x, paint=fn(x) => x)",
            "dsl.unknown-handler-clause",
        ),
        (
            "play : Function[Integer, Integer] !{}\nplay(n) = if n == 0 then n else perform palette.paint(n)",
            "dsl.effect-row-mismatch",
        ),
        (
            "play : Function[Integer, Integer] !{palette, palette}\nplay(n) = perform palette.paint(n)",
            "dsl.duplicate-effect-instance",
        ),
        (
            "play : Function[Integer, Integer] !{absent}\nplay(n) = n",
            "dsl.unknown-effect-instance",
        ),
        (
            "play(n: Integer) = perform palette.paint(n)\nroute keys cc 9 -> delay.feedback using play",
            "dsl.unhandled-effects",
        ),
        (
            "play(n: Integer) = perform palette.paint(n)\naliased = play\nleaked = aliased(0)",
            "dsl.unhandled-effects",
        ),
        (
            "play(n: Integer) = n + 1\nroute keys cc 9 -> delay.feedback using play",
            "dsl.midi-mapping-value",
        ),
        (
            "play(n: Integer) = n\nroute keys note 32 -> delay.feedback using play",
            "dsl.midi-mapping-route",
        ),
    ] {
        diagnostic(
            &format!("effect palette.paint(Integer): Integer\n{body}\n"),
            code,
        );
    }
}
