//! Typed runtime attachments used by the checked preparation path.

use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use neume_dsl::{
    Compiler, DslType, ElaboratedProgramCodec, ExpandedProgram, ForeignOperationSignature,
    PackageValue, RuntimeProviderError, RuntimeProviders, parse, schedule,
    schedule_with_runtime_providers,
};
use neume_package::{PackageRegistry, RegistryId, RegistrySnapshot, StableKey};

const HANDLER: &str = r"
effect input_curve.map(Integer): Integer
drive = foreign_handler(input_curve, 'test.midi', 'map.v1')
";

fn registry() -> RegistrySnapshot {
    PackageRegistry::new(RegistryId::new("test.foreign-handlers").unwrap()).snapshot()
}

fn key(value: &str) -> StableKey {
    StableKey::new(value).unwrap()
}

fn signature(result: DslType) -> BTreeMap<String, ForeignOperationSignature> {
    BTreeMap::from([(
        "map".to_owned(),
        ForeignOperationSignature {
            parameters: vec![DslType::Integer],
            result,
        },
    )])
}

fn providers(
    invoke: impl Fn(&str, &[PackageValue]) -> Result<PackageValue, String> + Send + Sync + 'static,
) -> RuntimeProviders {
    let mut providers = RuntimeProviders::new();
    providers
        .bind(
            key("test.midi"),
            key("map.v1"),
            signature(DslType::Integer),
            invoke,
        )
        .unwrap();
    providers
}

fn compile(
    source: &str,
    providers: &RuntimeProviders,
) -> Result<ExpandedProgram, Vec<neume_dsl::CompileDiagnostic>> {
    Compiler::new(&registry())
        .with_runtime_providers(providers)
        .elaborate(&parse(source).unwrap())
}

fn increment(_: &str, args: &[PackageValue]) -> Result<PackageValue, String> {
    let [PackageValue::Integer(value)] = args else {
        return Err("expected one integer".to_owned());
    };
    Ok(PackageValue::Integer(value + 1))
}

#[test]
fn a_foreign_handler_resumes_the_computation_and_keeps_its_scoped_identity() {
    let source = format!(
        "{HANDLER}answer = with instance control : input_curve in handle(compose_handlers(drive, foreign_handler(control, 'test.midi', 'map.v1')), perform control.map(3) + perform input_curve.map(9))\n"
    );
    let result = compile(&source, &providers(increment)).unwrap();
    let (_, answer) = result
        .definitions
        .iter()
        .find(|(name, _)| name == "answer")
        .unwrap();
    assert_eq!(answer.value, Some(PackageValue::Integer(14)));
    assert!(
        result
            .canonical()
            .contains("foreign_call(test.midi,map.v1,map,Integer,")
    );
    let encoded = ElaboratedProgramCodec::encode(&result).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&encoded).unwrap(), result);
    let formatted = neume_dsl::unparse::unparse(&parse(&source).unwrap());
    assert!(formatted.contains("foreign_handler(control, 'test.midi', 'map.v1')"));
}

#[test]
fn preparation_calls_the_attached_provider_for_each_midi_value() {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let providers = providers(move |operation, args| {
        observed.fetch_add(1, Ordering::Relaxed);
        assert_eq!(operation, "map");
        let [PackageValue::Integer(value)] = args else {
            return Err("expected integer".to_owned());
        };
        Ok(PackageValue::Integer(value / 2))
    });
    let program = parse(&format!("{HANDLER}curve(cc: Integer) = handle(drive, perform input_curve.map(cc))\nroute knobs cc 74 -> repeats.'feedback' using curve\n")).unwrap();
    let scheduled = schedule_with_runtime_providers(
        &program,
        &registry(),
        &|_: &ExpandedProgram| Ok(Vec::new()),
        &neume_pattern_transform::default_registry(),
        &providers,
    )
    .unwrap();
    assert_eq!(
        scheduled.midi_cc_maps["curve"],
        std::array::from_fn(|cc| (cc / 2) as u8)
    );
    assert_eq!(calls.load(Ordering::Relaxed), 128);
}

#[test]
fn a_foreign_result_can_materialize_a_pattern() {
    let program = parse(&format!("{HANDLER}voice lead on keys = handle(drive, \"C4\" |> transpose(perform input_curve.map(2)))\n")).unwrap();
    let scheduled = schedule_with_runtime_providers(
        &program,
        &registry(),
        &|_: &ExpandedProgram| Ok(Vec::new()),
        &neume_pattern_transform::default_registry(),
        &providers(increment),
    )
    .unwrap();
    let plain = schedule(&parse("voice lead on keys = \"C4\" |> transpose(3)\n").unwrap()).unwrap();
    assert_eq!(scheduled.voices, plain.voices);
}

#[test]
fn provider_names_coverage_signatures_and_results_are_checked() {
    let source = format!("{HANDLER}answer = handle(drive, perform input_curve.map(3))\n");
    let mut wrong_signature = RuntimeProviders::new();
    wrong_signature
        .bind(
            key("test.midi"),
            key("map.v1"),
            signature(DslType::Bool),
            increment,
        )
        .unwrap();
    for (source, providers, code) in [
        (
            source.clone(),
            RuntimeProviders::new(),
            "dsl.foreign-provider-missing",
        ),
        (
            source.clone(),
            wrong_signature,
            "dsl.foreign-handler-signature",
        ),
        (
            format!("effect input_curve.read(): Integer\n{source}"),
            providers(increment),
            "dsl.foreign-handler-coverage",
        ),
        (
            source.clone(),
            providers(|_, _| Ok(PackageValue::Bool(false))),
            "dsl.foreign-provider-result",
        ),
        (
            source.clone(),
            providers(|_, _| Err("snapshot is missing".to_owned())),
            "dsl.foreign-provider-call",
        ),
        (
            source.replace("'test.midi'", "'Bad key'"),
            providers(increment),
            "dsl.foreign-handler-key",
        ),
    ] {
        let errors = compile(&source, &providers).unwrap_err();
        assert!(
            errors.iter().any(|error| error.code.as_ref() == code),
            "{errors:#?}"
        );
    }
}

#[test]
fn a_law_checks_the_attached_curve_and_returns_its_first_counterexample() {
    let source = format!(
        "{HANDLER}adjacent(cc: Integer) = perform input_curve.map(cc) <= perform input_curve.map(cc + 1)\n\
         expected(cc: Integer) = true\n\
         effect law input_curve.monotone = adjacent == expected\n\
         check law input_curve.monotone using drive over [range(0, 126)]\n"
    );
    let expanded = compile(&source, &providers(increment)).unwrap();
    let report = &expanded.law_checks[0];
    assert_eq!(report.law, "input_curve.monotone");
    assert_eq!(report.cases, 127);
    let bytes = ElaboratedProgramCodec::encode(&expanded).unwrap();
    assert_eq!(ElaboratedProgramCodec::decode(&bytes).unwrap(), expanded);
    let regressing = providers(|operation, values| {
        if values == [PackageValue::Integer(67)] {
            return Ok(PackageValue::Integer(60));
        }
        increment(operation, values)
    });
    let errors = compile(&source, &regressing).unwrap_err();
    assert_eq!(errors[0].code.as_ref(), "dsl.effect-law-violation");
    assert!(
        errors[0]
            .message
            .contains("for (66): left returned false, right returned true")
    );
}

#[test]
fn duplicate_and_nonportable_attachments_are_rejected() {
    let mut providers = providers(increment);
    assert!(matches!(
        providers.bind(
            key("test.midi"),
            key("map.v1"),
            signature(DslType::Integer),
            increment
        ),
        Err(RuntimeProviderError::Duplicate { .. })
    ));
    assert!(matches!(
        providers.bind(
            key("test.midi"),
            key("pattern.v1"),
            signature(DslType::Pattern),
            increment
        ),
        Err(RuntimeProviderError::NonPortable { .. })
    ));
}
