//! Prepare a MIDI route with a calibration table supplied by another application.

use std::collections::BTreeMap;
use std::error::Error;

use neume_dsl::{DslType, ForeignOperationSignature, PackageValue};
use neume_live::from_program_with_scheduler;

const SCORE: &str = include_str!("../../../examples/integrations/foreign-midi/score.neu");

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("supply a JSON calibration file with 128 MIDI values")?;
    let values: Vec<u8> = serde_json::from_reader(std::fs::File::open(path)?)?;
    let table: [u8; 128] = values
        .try_into()
        .map_err(|_| "the calibration needs exactly 128 values")?;
    if !table.is_ascii() {
        return Err("the calibration values must be in 0..127".into());
    }

    let root = neume_standard::standard()?;
    let mut providers = root.runtime_providers().clone();
    providers.bind(
        "org.example.controller".to_owned().try_into()?,
        "lookup.v1".to_owned().try_into()?,
        BTreeMap::from([(
            "lookup".to_owned(),
            ForeignOperationSignature {
                parameters: vec![DslType::Integer],
                result: DslType::Integer,
            },
        )]),
        move |_, arguments| {
            let [PackageValue::Integer(cc @ 0..=127)] = arguments else {
                return Err("lookup needs a MIDI value from 0 to 127".to_owned());
            };
            Ok(PackageValue::Integer(i64::from(table[*cc as usize])))
        },
    )?;
    let root = root.clone().with_runtime_providers(providers);
    let program = neume_dsl::parse(SCORE)?;
    let session = from_program_with_scheduler(&program, "foreign MIDI calibration", |program| {
        root.schedule(program)
    })?;
    let prepared = session
        .routes
        .first()
        .and_then(|route| route.cc_map.as_deref())
        .ok_or("the calibration route did not prepare")?;
    assert_eq!(prepared, table);
    for cc in [0, 40, 64, 127] {
        println!("CC 74 value {cc:3} -> {:3}", prepared[cc]);
    }
    Ok(())
}
