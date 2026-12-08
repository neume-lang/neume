//! Same-source semantic smoke for native and freestanding WebAssembly builds.

use std::{collections::BTreeMap, sync::Arc};

use neume_app::{
    ApplicationCompositionRoot,
    document::{DocumentError, DocumentSession},
    source_document::{
        ApplicationDocument, ApplicationDocumentError, ApplicationDocumentRead,
        ApplicationSourceEdit, ApplicationSourceKind, DocumentCommand,
    },
};
use neume_dsl::{
    DslType, ForeignOperationSignature, PackageValue, RuntimeProviders,
    diagnostic::Diagnostic,
    parse,
    resolver::{ProjectModuleSource, ResolverError},
    voice_spans::voice_spans,
};
use neume_package::{RegistryId, StableKey};
use neume_pattern_transform::default_registry;

const LARGE_SCORE: &str = include_str!("../../../examples/compositions/microhouse_d_dorian.neu");
const NIGHT_AXIS: &str =
    include_str!("../../../examples/compositions/night_axis/night_axis_master.neu");
const OVERRIDE_DELAY: &str = include_str!("../../../examples/small/effects/override_delay.neu");
const PHRASE: &str = concat!(
    "import '../motifs/phrase'\n",
    "voice phrase with synth :pluck = theme |> transpose(2)\n",
);

fn check_midi_override(app: &ApplicationCompositionRoot) {
    let program = parse(OVERRIDE_DELAY).expect("override score parses");
    let schedule = app.schedule(&program).expect("override score prepares");
    for (mapping, trim, ceiling) in [("feedback_cc", 8, 95), ("mix_cc", 12, 110)] {
        assert_eq!(
            schedule.midi_cc_maps[mapping],
            std::array::from_fn(|cc| (cc + trim).min(ceiling) as u8)
        );
    }
}

fn check_foreign_provider(app: &ApplicationCompositionRoot) {
    let mut providers = RuntimeProviders::new();
    providers
        .bind(
            StableKey::new("test.browser").unwrap(),
            StableKey::new("curve.v1").unwrap(),
            BTreeMap::from([(
                "map".to_owned(),
                ForeignOperationSignature {
                    parameters: vec![DslType::Integer],
                    result: DslType::Integer,
                },
            )]),
            |_, args| {
                let [PackageValue::Integer(cc)] = args else {
                    return Err("expected a MIDI value".to_owned());
                };
                Ok(PackageValue::Integer(cc / 2))
            },
        )
        .unwrap();
    let source = "\
effect curve.map(Integer): Integer
reader = foreign_handler(curve, 'test.browser', 'curve.v1')
adjacent(cc: Integer) = perform curve.map(cc) <= perform curve.map(cc + 1)
increasing(cc: Integer) = true
effect law curve.monotone = adjacent == increasing
check law curve.monotone using reader over [range(0, 126)]
cc_map(cc: Integer) = handle(reader, perform curve.map(cc))
panel = {fader={level=0}, trim=4}
fader = field_lens(panel, :fader)
level = compose_lenses(fader, field_lens(panel.fader, :level))
check lens level over [[panel], [0, 63]]
step(gesture: <turn>, cc: Integer) = let next = set(level, panel, cc_map(cc)) in {level=view(level, next)}
macro dimmer using step
input controls : midi 'virtual'
route controls cc 74 -> echoes.'feedback' using cc_map
route controls -> macro dimmer where
    cc 71 -> :turn
    level -> echoes.'mix'
";
    let source = parse(source).unwrap();
    let schedule = app
        .clone()
        .with_runtime_providers(providers)
        .schedule(&source)
        .unwrap();
    assert_eq!(
        schedule.midi_cc_maps["cc_map"],
        std::array::from_fn(|cc| (cc / 2) as u8)
    );
    assert_eq!(
        schedule.performance_macros["dimmer"].step("turn", 0, 127),
        Some((0, &[63][..]))
    );
}

fn check_application_document(app: &ApplicationCompositionRoot) {
    let source = "@title 'Tāla'\nvoice phrase with synth :pluck = \"60 62\"\n";
    let open = || DocumentCommand::Open {
        label: "phrase.neu".into(),
        source: source.into(),
    };
    let mut document = ApplicationDocument::default();
    let draft = document.start_compile(open()).unwrap().unwrap();
    let revision = document.snapshot(1).draft.unwrap().document_revision;
    let foreign = ApplicationDocument::default()
        .start_compile(open())
        .unwrap()
        .unwrap();
    assert!(matches!(
        document.retain_compiled(foreign),
        Err(ApplicationDocumentError::StateUnavailable)
    ));

    let program = parse(draft.text()).unwrap();
    assert_eq!(app.schedule(&program).unwrap().voices["phrase"].len(), 2);
    let compiled = document.retain_compiled(draft).unwrap();
    document.mark_sounding(compiled, 1).unwrap();

    let inside_title_glyph = source.find('ā').unwrap() + 1;
    assert!(matches!(
        document.start_compile(DocumentCommand::ApplyEdits {
            expected_document_revision: revision,
            edits: vec![ApplicationSourceEdit {
                start: inside_title_glyph,
                end: inside_title_glyph,
                replacement: "x".into(),
            }],
        }),
        Err(ApplicationDocumentError::Document(
            DocumentError::InvalidRange { .. }
        ))
    ));

    let invalid = document
        .start_compile(DocumentCommand::Replace {
            expected_document_revision: revision,
            source: "voice phrase with synth :pluck =\n".into(),
        })
        .unwrap()
        .unwrap();
    let error = parse(invalid.text()).unwrap_err();
    let diagnostic = Diagnostic::from_walk_error(&error, invalid.text(), invalid.label());
    document.reject_compile(&invalid, Some(diagnostic));
    let snapshot = document.snapshot(2);
    assert_eq!(snapshot.diagnostic.unwrap().code, "E_PARSE");
    assert_eq!(snapshot.sounding_runtime_revision, Some(1));
    assert_eq!(snapshot.compiled.unwrap().document_revision, revision);
    let chunk = document
        .read(ApplicationDocumentRead {
            source: ApplicationSourceKind::Sounding,
            document_revision: revision,
            offset: 0,
            limit_bytes: 64,
        })
        .unwrap();
    assert_eq!(chunk.text, source);
}

fn main() {
    let program = parse(LARGE_SCORE).expect("the maintained large score parses");
    let spans = voice_spans(LARGE_SCORE);
    assert!(LARGE_SCORE.len() > 16 * 1024);
    assert_eq!(
        spans.len(),
        program
            .statements
            .iter()
            .filter(|statement| matches!(statement, neume_dsl::Stmt::VoiceDecl { .. }))
            .count()
    );
    assert!(spans.iter().any(|(name, _)| name == "kick"));
    assert!(!parse(NIGHT_AXIS).unwrap().statements.is_empty());
    assert!(!voice_spans(NIGHT_AXIS).is_empty());

    let app = ApplicationCompositionRoot::assemble(
        RegistryId::new("test.application.portable").unwrap(),
        [],
        Arc::new(default_registry()),
    )
    .expect("application assembles without host resources");
    check_midi_override(&app);
    check_foreign_provider(&app);
    check_application_document(&app);
    let mut document = DocumentSession::default();
    let initial = document.load(PHRASE, None).unwrap();
    assert_eq!(document.request_compile(), initial);
    let modules = ProjectModuleSource::new(
        [
            ("motifs/phrase.neu", "import './cells'\nexport theme\n"),
            (
                "motifs/cells.neu",
                "let theme = \"c4@2 [e4@2 g4] c5\"\nlet private = \"60\"\n",
            ),
        ],
        &[],
    )
    .expect("project module snapshot");
    let voice = parse(document.source()).expect("edited source parses");
    let voice = modules
        .resolve(&voice, "scores")
        .expect("resolve the snapshotted imports");
    assert!(!voice.statements.iter().any(
        |statement| matches!(statement, neume_dsl::Stmt::LetDecl { name, .. } if name == "private")
    ));
    let outside = parse("import '../../outside'\n").unwrap();
    assert!(matches!(
        modules.resolve(&outside, "scores"),
        Err(ResolverError::ProjectPath { .. })
    ));
    let traced = app
        .schedule_traced(&voice)
        .expect("application schedules and traces");
    let events: Vec<_> = traced.schedule.voices["phrase"]
        .events()
        .iter()
        .map(|event| (event.start_tick(), event.duration_ticks(), event.pitch()))
        .collect();
    assert_eq!(
        events,
        [
            (0, 960, 62),
            (960, 320, 66),
            (1280, 160, 69),
            (1440, 480, 74)
        ]
    );
    let [application] = traced.trace.transform_applications.as_slice() else {
        panic!("trace should contain one transform application");
    };
    assert_eq!(application.voice, "phrase");
    assert_eq!(application.transform, "transpose");
    assert_eq!(application.args, ["2"]);
    let accepted = document.finish_compile(initial, true).unwrap();
    assert!(document.mark_sounding(accepted));

    let malformed = "voice phrase with synth :pluck =\n";
    let invalid = document.replace(initial, malformed).unwrap();
    assert_eq!(document.request_compile(), invalid);
    let error = parse(document.source()).expect_err("missing voice body diagnoses");
    let diagnostic = Diagnostic::from_walk_error(&error, document.source(), "fixture.neu");
    assert_eq!(diagnostic.code.0, "E_PARSE");
    assert!(document.finish_compile(invalid, false).is_none());
    assert_eq!(document.sounding_revision(), Some(initial));

    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    {
        let admitted = format!(
            "voice phrase on default = {}\"64\"\n",
            "\"60\" >> ".repeat(15)
        );
        assert!(parse(&admitted).is_ok());
        let nested = format!(
            "voice phrase on default = {}\"64\"\n",
            "\"60\" >> ".repeat(256)
        );
        let error = parse(&nested).expect_err("deep syntax is rejected before walking");
        assert!(matches!(
            error,
            neume_dsl::walk::WalkError::SyntaxDepthLimit { .. }
        ));
        assert_eq!(
            Diagnostic::from_walk_error(&error, &nested, "deep.neu")
                .code
                .0,
            "E_PARSE_LIMIT"
        );
        assert!(voice_spans(&nested).is_empty());
    }
}
