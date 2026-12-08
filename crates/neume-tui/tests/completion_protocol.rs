//! TUI/editor completion protocol tests.

use neume_app::completion::{ApplicabilityRecord, completion_response};
use neume_package::{
    CompletionQuery, ComponentContract, ComponentError, ComponentImplementation, ComponentKind,
    ComponentParameter, ComponentRequest, ObjectSort, PackageContract, PackageDefinition,
    PackageId, PackageRegistry, PackageValue, PackageVersion, ParameterValueKind, RegistryId,
    StableKey,
};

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
    StableKey::new(value).expect("fixture key")
}

#[test]
fn protocol_exposes_parameters_and_labels_bridge_requirements() {
    let component_key = key("example.transform.revoice");
    let mut contract = PackageContract::new(
        PackageId::new("org.example.editor").expect("package id"),
        PackageVersion::new(1, 0, 0),
        "Editor fixture",
    );
    contract.vocabulary.object_sorts.push(ObjectSort {
        key: key("example.sort.sonority"),
        description: "Tonal sonority.".to_owned(),
    });
    contract.typed_transforms.push(
        ComponentContract::new(
            component_key.clone(),
            ComponentKind::TypedTransform,
            "Revoice a sonority.",
            "Tonal sonorities in the fixture register.",
            "Select a sonority in the supported register.",
        )
        .with_input_sort(key("example.sort.sonority"))
        .with_output_sort(key("example.sort.sonority"))
        .with_parameters(vec![ComponentParameter::optional(
            key("texture"),
            ParameterValueKind::Text,
            "Named voicing texture.",
        )]),
    );
    let mut registry =
        PackageRegistry::new(RegistryId::new("test.editor.completion").expect("registry id"));
    let snapshot = registry
        .register(PackageDefinition::new(contract).with_component(Echo(component_key)))
        .expect("package registers");

    let response = completion_response(
        &snapshot,
        &CompletionQuery {
            inferred_sort: Some(key("example.sort.series")),
            include_requires_bridge: true,
            ..CompletionQuery::default()
        },
    );
    assert_eq!(response.version, 2);
    assert_eq!(response.items.len(), 1);
    assert_eq!(response.items[0].parameters[0].key, "texture");
    assert!(matches!(
        response.items[0].applicability,
        ApplicabilityRecord::RequiresBridge { ref from, ref to }
            if from == "example.sort.series" && to == "example.sort.sonority"
    ));

    let json = serde_json::to_value(&response).expect("protocol serializes");
    assert_eq!(
        json["items"][0]["applicability"]["status"],
        "requires_bridge"
    );
    assert_eq!(json["items"][0]["parameters"][0]["value_kind"], "text");
    assert_eq!(
        json["items"][0]["applicability_explanation"],
        "Tonal sonorities in the fixture register."
    );
    assert_eq!(
        json["items"][0]["remediation"],
        "Select a sonority in the supported register."
    );
}
