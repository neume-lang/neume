use std::collections::BTreeMap;

use neume_dsl::{DslType, ForeignOperationSignature, RuntimeProviders};
use neume_package::{PackageValue, StableKey};

pub(super) fn standard_runtime_providers() -> RuntimeProviders {
    let mut providers = RuntimeProviders::new();
    providers
        .bind(
            StableKey::new("org.neume.midi").expect("built-in provider key"),
            StableKey::new("range.v1").expect("built-in handler key"),
            BTreeMap::from([(
                "map".to_owned(),
                ForeignOperationSignature {
                    parameters: vec![DslType::Integer; 3],
                    result: DslType::Integer,
                },
            )]),
            |_, arguments| {
                let [
                    PackageValue::Integer(cc @ 0..=127),
                    PackageValue::Integer(low @ 0..=127),
                    PackageValue::Integer(high @ 0..=127),
                ] = arguments
                else {
                    return Err("map takes a MIDI value and two endpoints in 0..127".to_owned());
                };
                if low > high {
                    return Err("the lower endpoint exceeds the upper endpoint".to_owned());
                }
                Ok(PackageValue::Integer(low + (cc * (high - low) + 63) / 127))
            },
        )
        .expect("built-in MIDI handler has one portable signature");
    providers
}
