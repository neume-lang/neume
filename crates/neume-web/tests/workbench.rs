//! Exercise the same JSON commands used by the browser compiler worker.

use neume_web::Workbench;
use serde_json::{Value, json};

const FIRST_LOOP: &str = include_str!("../../../examples/workbench/first-loop.neu");

fn request(engine: &mut Workbench, command: &Value) -> Value {
    serde_json::from_slice(&engine.dispatch(&serde_json::to_vec(command).unwrap())).unwrap()
}

#[test]
fn an_invalid_edit_preserves_the_playing_score_and_its_render() {
    let mut engine = Workbench::default();
    let doc = request(
        &mut engine,
        &json!({
            "operation": "compile",
            "command": { "operation": "open", "label": "first-loop.neu", "source": FIRST_LOOP },
        }),
    );
    assert_eq!(doc["status"], "compiled", "{doc}");
    let rendered = request(
        &mut engine,
        &json!({ "operation": "render", "sample_rate": 48000 }),
    );
    assert_eq!(rendered["status"], "rendered", "{rendered}");
    let pcm = engine.audio().to_vec();
    assert_eq!(pcm.len(), 2 * rendered["frames"].as_u64().unwrap() as usize);
    assert!(pcm.iter().all(|sample| sample.is_finite()));
    assert!(pcm.iter().any(|sample| sample.abs() > 1.0e-5));
    assert_eq!(
        request(
            &mut engine,
            &json!({ "operation": "queue_playback", "revision": 1 })
        )["status"],
        "queued",
    );
    let receipt = request(
        &mut engine,
        &json!({ "operation": "sounding", "revision": 1 }),
    );
    assert_eq!(receipt["status"], "sounding");

    let rejected = request(
        &mut engine,
        &json!({
            "operation": "compile",
            "command": { "operation": "replace", "expected_document_revision": 1, "source": "voice broken =" },
        }),
    );
    assert_eq!(rejected["status"], "rejected");
    assert_eq!(rejected["document"]["draft"]["document_revision"], 2);
    assert_eq!(rejected["document"]["compiled"]["document_revision"], 1);
    assert_eq!(rejected["document"]["sounding"]["document_revision"], 1);
    assert!(rejected["message"].as_str().unwrap().contains("E_PARSE"));
    let rerendered = request(
        &mut engine,
        &json!({ "operation": "render", "sample_rate": 48000 }),
    );
    assert_eq!(rerendered, rendered);
    assert_eq!(engine.audio(), pcm);
}

#[test]
fn queued_launch_retains_its_source_after_a_newer_check() {
    let mut engine = Workbench::default();
    let score = concat!(
        "@bpm 120\n@meter 3/8\ntempo at bar 1 = 60\n",
        "voice drums with kit = pattern [\n    \"bd ~ ~\"\n    \"sd ~ ~\"\n]\n",
    );
    let opened = request(
        &mut engine,
        &json!({
            "operation": "compile",
            "command": { "operation": "open", "label": "meter.neu", "source": score },
        }),
    );
    assert_eq!(opened["status"], "compiled", "{opened}");
    let rendered = request(
        &mut engine,
        &json!({ "operation": "render", "sample_rate": 48000 }),
    );
    assert_eq!(rendered["frames"], 108_000, "{rendered}");
    let grid = &rendered["grid"];
    assert_eq!(grid["beat_ticks"], 240);
    assert_eq!(grid["bar_ticks"], 720);
    assert_eq!(grid["end_tick"], 1440);
    assert_eq!(
        grid["tempo"],
        json!([
            { "tick": 0, "frame": 0.0, "frames_per_tick": 50.0 },
            { "tick": 720, "frame": 36_000.0, "frames_per_tick": 100.0 },
        ])
    );
    assert_eq!(
        request(
            &mut engine,
            &json!({ "operation": "queue_playback", "revision": 1 })
        )["status"],
        "queued"
    );
    let updated = request(
        &mut engine,
        &json!({
            "operation": "compile",
            "command": { "operation": "replace", "expected_document_revision": 1, "source": FIRST_LOOP },
        }),
    );
    assert_eq!(updated["status"], "compiled", "{updated}");
    assert!(updated["document"]["sounding"].is_null());
    assert_eq!(
        request(
            &mut engine,
            &json!({ "operation": "sounding", "revision": 1 })
        )["status"],
        "sounding"
    );
    let snapshot = json!({ "operation": "compile", "command": {
        "operation": "apply_edits", "expected_document_revision": 2, "edits": [],
    }});
    let document = request(&mut engine, &snapshot)["document"].clone();
    assert_eq!(document["compiled"]["document_revision"], 2);
    assert_eq!(document["sounding"]["document_revision"], 1);
    assert_eq!(
        request(
            &mut engine,
            &json!({ "operation": "queue_playback", "revision": 2 })
        )["status"],
        "queued"
    );
    assert_eq!(
        request(&mut engine, &json!({ "operation": "stop_playback" }))["status"],
        "stopped"
    );
    assert_eq!(
        request(
            &mut engine,
            &json!({ "operation": "sounding", "revision": 2 })
        )["status"],
        "error"
    );
    assert!(request(&mut engine, &snapshot)["document"]["sounding"].is_null());
}

#[test]
fn preview_reports_a_native_route_without_rendering_it() {
    let mut engine = Workbench::default();
    let doc = request(
        &mut engine,
        &json!({
            "operation": "compile",
            "command": {
                "operation": "open", "label": "external.neu",
                "source": "bus external : midi 'keyboard'\nvoice lead on external = \"60\"\n",
            },
        }),
    );
    assert_eq!(doc["status"], "compiled", "{doc}");
    let response = request(
        &mut engine,
        &json!({ "operation": "render", "sample_rate": 48000 }),
    );
    assert_eq!(response["status"], "error");
    assert!(
        response["message"]
            .as_str()
            .unwrap()
            .contains("built-in synth")
    );
    assert!(engine.audio().is_empty());
}

#[test]
fn suggestions_follow_the_cursor_kind_and_current_package_import() {
    let mut engine = Workbench::default();
    let source = "use org.neume.structure.cyclic_interlocking as cycle\npart = cycle.point";
    let package = request(
        &mut engine,
        &json!({
            "operation": "complete", "context": "expression",
            "prefix": "cycle.point", "source": source, "cursor": source.len(),
        }),
    );
    let items = package["items"].as_array().unwrap();
    let constructor = items
        .iter()
        .find(|item| item["insert"] == "cycle.pointed_cycle")
        .expect("qualified constructor is suggested");
    assert!(constructor["import"].is_null());
    assert!(!constructor["summary"].as_str().unwrap().is_empty());

    let source = "voice answer with synth :so";
    let presets = request(
        &mut engine,
        &json!({
            "operation": "complete", "context": "preset",
            "prefix": "so", "source": source, "cursor": source.len(),
        }),
    );
    let presets = presets["items"].as_array().unwrap();
    assert!(presets.iter().any(|item| item["insert"] == "soft_lead"));
    assert!(presets.iter().all(|item| item["kind"] == "Synth preset"));
}
