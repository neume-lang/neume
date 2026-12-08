//! Active-package and typed-sort completion integration regressions.

use crossterm::event::{KeyCode, KeyModifiers};
use neume_app::completion::{
    ApplicabilityRecord, SourceCompletionContext, contextual_completion_response,
};
use neume_dsl::parse;
use neume_package::{
    ComponentContract, ComponentError, ComponentImplementation, ComponentKind, ComponentParameter,
    ComponentRequest, ObjectSort, PackageContract, PackageDefinition, PackageId, PackageRegistry,
    PackageValue, PackageVersion, ParameterValueKind, RegistryId, StableKey,
};
use neume_tui::event::key_mod;
use neume_tui::{App, Focus};

#[derive(Clone)]
struct Echo(StableKey);

impl ComponentImplementation for Echo {
    fn key(&self) -> StableKey {
        self.0.clone()
    }

    fn invoke(&self, request: &ComponentRequest) -> Result<PackageValue, ComponentError> {
        Ok(request.input.clone())
    }
}

fn key(value: &str) -> StableKey {
    StableKey::new(value).unwrap()
}

fn package(value: &str) -> PackageId {
    PackageId::new(value).unwrap()
}

fn registry() -> neume_package::RegistrySnapshot {
    let mut registry =
        PackageRegistry::new(RegistryId::new("test.tui.contextual-completion").unwrap());
    let transpose = key("example.transform.transpose");
    let interlock = key("example.transform.interlock");
    let mut active = PackageContract::new(
        package("org.example.active"),
        PackageVersion::new(1, 0, 0),
        "Active package",
    );
    active.vocabulary.object_sorts.extend([
        ObjectSort {
            key: key("example.sort.pitch"),
            description: "Pitch material.".to_owned(),
        },
        ObjectSort {
            key: key("example.sort.cycle"),
            description: "Cyclic material.".to_owned(),
        },
    ]);
    active.typed_transforms.extend([
        ComponentContract::new(
            transpose.clone(),
            ComponentKind::TypedTransform,
            "Transpose pitch material.",
            "Applies to pitch material when transposition is available.",
            "Select pitch material or install the required capability.",
        )
        .with_input_sort(key("example.sort.pitch"))
        .with_output_sort(key("example.sort.pitch"))
        .requiring(vec![key("example.capability.transpose")])
        .providing(vec![key("example.capability.transpose")])
        .with_parameters(vec![ComponentParameter::required(
            key("interval"),
            ParameterValueKind::Integer,
            "Signed interval.",
        )]),
        ComponentContract::new(
            interlock.clone(),
            ComponentKind::TypedTransform,
            "Interlock cyclic material.",
            "Applies to a cyclic source.",
            "Insert a pitch-to-cycle bridge before interlocking.",
        )
        .with_input_sort(key("example.sort.cycle"))
        .with_output_sort(key("example.sort.cycle")),
    ]);
    registry
        .register(
            PackageDefinition::new(active)
                .with_component(Echo(transpose))
                .with_component(Echo(interlock)),
        )
        .unwrap();

    let foreign = key("foreign.transform.hidden");
    let mut inactive = PackageContract::new(
        package("org.example.inactive"),
        PackageVersion::new(1, 0, 0),
        "Inactive package",
    );
    inactive.typed_transforms.push(ComponentContract::new(
        foreign.clone(),
        ComponentKind::TypedTransform,
        "Must not leak through active imports.",
        "Applies only to the inactive package.",
        "Import the inactive package explicitly.",
    ));
    registry
        .register(PackageDefinition::new(inactive).with_component(Echo(foreign)))
        .unwrap()
}

fn program() -> neume_dsl::Program {
    parse("use org.example.active as active\n").unwrap()
}

fn context() -> SourceCompletionContext {
    SourceCompletionContext {
        inferred_sort: Some(key("example.sort.pitch")),
        available_capabilities: [key("example.capability.transpose")].into_iter().collect(),
        include_requires_bridge: true,
    }
}

#[test]
fn active_imports_filter_packages_and_sort_mismatches_are_explicit_bridges() {
    let response = contextual_completion_response(&registry(), Some(&program()), &context());
    assert_eq!(response.items.len(), 2);
    assert!(
        response
            .items
            .iter()
            .all(|item| item.package == "org.example.active")
    );
    let transpose = response
        .items
        .iter()
        .find(|item| item.key == "example.transform.transpose")
        .unwrap();
    assert_eq!(transpose.applicability, ApplicabilityRecord::Applicable);
    assert_eq!(transpose.parameters[0].value_kind, "integer");
    let interlock = response
        .items
        .iter()
        .find(|item| item.key == "example.transform.interlock")
        .unwrap();
    assert_eq!(
        interlock.applicability,
        ApplicabilityRecord::RequiresBridge {
            from: "example.sort.pitch".to_owned(),
            to: "example.sort.cycle".to_owned(),
        }
    );
    assert_eq!(
        interlock.remediation,
        "Insert a pitch-to-cycle bridge before interlocking."
    );
}

#[test]
fn missing_capability_never_surfaces_an_inapplicable_transform() {
    let mut context = context();
    context.available_capabilities.clear();
    let response = contextual_completion_response(&registry(), Some(&program()), &context);
    assert!(
        response
            .items
            .iter()
            .all(|item| item.key != "example.transform.transpose")
    );
}

#[test]
fn meta_slash_opens_real_registry_completion_and_enter_queues_metadata() {
    neume_tui::widgets::instrument_picker::skip_plugin_scan_for_tests();
    let mut app = App::new();
    app.focus = Focus::Source;
    app.snapshot.program = Some(std::sync::Arc::new(program()));
    app.install_completion_registry(registry());
    *app.source_completion.context_mut() = context();
    app.snapshot.request_playing(true);
    app.snapshot.request_transport_tick(777);

    app.handle_event(&key_mod(KeyCode::Char('/'), KeyModifiers::ALT));
    assert!(app.source_completion.is_open());
    app.handle_event(&neume_tui::event::key(KeyCode::Enter));

    let selected = app.source_completion.take_pending().unwrap();
    assert_eq!(selected.record.package, "org.example.active");
    assert!(app.snapshot.effective_playing());
    assert_eq!(app.snapshot.effective_transport_tick(), 777);
}
