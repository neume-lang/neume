//! Executable coverage for the canonical ergonomic authoring surface.

use neume_dsl::{Stmt, desugar_program, parse, schedule, unparse};

#[test]
fn ergonomic_declarations_round_trip_without_losing_surface_intent() {
    let source = concat!(
        "@scale :rast\n",
        "@root 'C4'\n",
        "instrument lead = synth :pluck\n",
        "percussion tabla = kit :tabla\n",
        "voice melody on lead = pattern [\n",
        "    \"^1 ^2 ^3 ^4\"\n",
        "    \"^5 ^4 ^3 ^2\"\n",
        "]\n",
        "voice pulse with kit :tabla = hits([1, 5, 9, 13], pitch=:dha)\n",
        "voices from pattern(\"60 62 64 65\", \"67 69 71 72\") using roles :hocket\n",
        "    role :hocket_a as upper on lead\n",
        "    role :hocket_b as lower on lead\n",
    );

    let program = parse(source).expect("ergonomic source parses");
    assert!(matches!(program.statements[2], Stmt::InstrumentDecl { .. }));
    assert!(matches!(program.statements[4], Stmt::VoiceDecl { .. }));
    assert!(matches!(
        program.statements[5],
        Stmt::InlineVoiceDecl { .. }
    ));
    assert!(matches!(program.statements[6], Stmt::RoleVoicesDecl { .. }));

    let canonical = unparse(&program);
    let reparsed = parse(&canonical).expect("canonical ergonomic source reparses");
    assert_eq!(program, reparsed);
}

#[test]
fn pattern_blocks_degrees_and_typed_percussion_schedule() {
    let source = concat!(
        "@scale :rast\n",
        "@root 'C4'\n",
        "instrument lead = synth :pluck\n",
        "percussion tabla = kit :tabla\n",
        "voice melody on lead = pattern [\n",
        "    \"^1 ^2 ^3 ^4\"\n",
        "    \"^5 ^4 ^3 ^2\"\n",
        "]\n",
        "voice groove on tabla = punctuation(:theka_teental, strength=0.75)\n",
        "voice accents on tabla = hits([1, 5, 9, 13], pitch=:dha, steps=16)\n",
        "voice walk on lead = mode_walk(:rast, steps=8, step=1)\n",
        "voice dense on lead = pattern(\"^1 ^3\", \"^5 ^3\") |> laya(numerator=2, denominator=1)\n",
        "voice local on lead = bar(\"^1 ^3\")\n",
    );
    let schedule = schedule(&parse(source).expect("parse")).expect("schedule");

    assert_eq!(schedule.voices["melody"].events().len(), 8);
    assert_eq!(schedule.voices["melody"].events()[0].pitch(), 60);
    assert_eq!(schedule.voices["melody"].events()[4].start_tick(), 1920);
    assert!(!schedule.voices["groove"].events().is_empty());
    assert_eq!(schedule.voices["accents"].events().len(), 4);
    assert_eq!(schedule.voices["accents"].events()[0].channel(), 9);
    assert_eq!(schedule.voices["walk"].events().len(), 8);
    assert_eq!(schedule.voices["dense"].events().len(), 8);
    assert_eq!(schedule.voices["local"].events().len(), 2);
}

#[test]
fn role_expansion_lowers_to_existing_bus_binding_and_role_transforms() {
    let source = concat!(
        "instrument pair = synth :pluck\n",
        "voices from \"60 62 64 65 67 69 71 72\" using roles :hocket\n",
        "    role :hocket_a as left on pair\n",
        "    role :hocket_b as right on pair\n",
    );
    let program = parse(source).expect("parse");
    let expanded = desugar_program(&program);
    assert_eq!(
        expanded
            .statements
            .iter()
            .filter(|statement| matches!(statement, Stmt::VoiceDecl { .. }))
            .count(),
        2
    );
    let schedule = schedule(&program).expect("schedule");
    assert_eq!(schedule.voices["left"].events().len(), 4);
    assert_eq!(schedule.voices["right"].events().len(), 4);
}

#[test]
fn configured_percussion_keeps_a_single_groove_and_resolves_its_sounds() {
    let source = concat!(
        "@root 'D3'\n",
        "@scale :yaman\n",
        "percussion hybrid = kit { bd: :kick808_bus, sd: 'snare909_bus' }\n",
        "bus stage = hybrid\n",
        "voice groove on stage = \"bd [hh hh] sd ~\"\n",
    );
    let program = parse(source).expect("configured kit parses");
    assert_eq!(parse(&unparse(&program)).unwrap(), program);
    neume_dsl::denote::denote(&program).expect("kit can be denoted");
    let scheduled = schedule(&program).expect("schedule");
    let kit = &scheduled.buses["stage"];
    assert_eq!(kit.channel, Some(neume_synth::DRUM_CHANNEL));
    assert_eq!(kit.drum_kit[&36], neume_synth::DrumKind::Kick808);
    assert_eq!(kit.drum_kit[&38], neume_synth::DrumKind::Snare909);
    assert!(!kit.drum_kit.contains_key(&42));
    assert_eq!(scheduled.voices.len(), 1);
    let events: Vec<_> = scheduled.voices["groove"]
        .events()
        .iter()
        .map(|event| (event.start_tick(), event.pitch()))
        .collect();
    assert_eq!(events, [(0, 36), (480, 42), (720, 42), (960, 38)]);
}

#[test]
fn configured_percussion_rejects_unknown_strokes_non_drums_and_repeated_aliases() {
    for (entries, diagnostic) in [
        ("unknown: :kick808_bus", "unknown drum stroke"),
        ("bd: :warm_pad", "needs an individual drum preset"),
        (
            "bd: :kick808_bus, kick: :kick909_bus",
            "mapped more than once",
        ),
    ] {
        let source = format!("percussion hybrid = kit {{ {entries} }}\n");
        let program = parse(&source).expect("the declaration is syntactically valid");
        let error = schedule(&program).unwrap_err();
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
}
