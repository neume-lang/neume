//! Exercise the same JSON commands used by the browser compiler worker.

use neume_web::Workbench;
use serde_json::{Value, json};

const FIRST_LOOP: &str = include_str!("../../../examples/workbench/first-loop.neu");

fn request(engine: &mut Workbench, command: &Value) -> Value {
    serde_json::from_slice(&engine.dispatch(&serde_json::to_vec(command).unwrap())).unwrap()
}

fn complete(engine: &mut Workbench, marked: &str, prefix: &str, suffix: &str) -> Value {
    let cursor = marked.find('¦').expect("test cursor");
    let source = marked.replacen('¦', "", 1);
    request(
        engine,
        &json!({
            "operation": "complete", "context": "expression", "source": source,
            "cursor": cursor, "start": cursor - prefix.len(), "end": cursor + suffix.len(), "prefix": prefix,
        }),
    )
}

fn inserts(response: &Value) -> Vec<&str> {
    response["items"]
        .as_array()
        .expect("completion response")
        .iter()
        .map(|item| item["insert"].as_str().expect("suggestion text"))
        .collect()
}

#[test]
fn argument_completion_follows_the_parent_call_and_inner_value() {
    let mut engine = Workbench::default();
    let head = "voice mixed with synth :pluck = \"60 [64 67] ~ 56\" |> ";
    for (tail, prefix, expected, hint) in [
        ("color(¦)", "", "[60, 64, 67], 0.25", "Editing notes"),
        ("color([60, 6¦", "6", "67", "MIDI key from 0 to 127"),
        ("color([60], 0.¦)", "0.", "0.25", "Editing chance"),
        ("color([60], 0.25, se¦)", "se", "seed = ", "Editing seed"),
        (
            "compose(color([60], 0.25), transpose(-¦",
            "-",
            "-12",
            "Editing pitch_steps",
        ),
        ("push_pull([(0, -¦", "-", "-12", "Editing offsets"),
        ("transpose(62¦)", "62", "", "Editing pitch_steps"),
        (
            "laya(numerator=2, denominator=¦)",
            "",
            "2",
            "Editing denominator",
        ),
    ] {
        let reply = complete(&mut engine, &format!("{head}{tail}\n"), prefix, "");
        assert_eq!(reply["status"], "argument_completions", "{tail}: {reply}");
        assert!(
            reply["hint"].as_str().unwrap().contains(hint),
            "{tail}: {reply}"
        );
        let items = inserts(&reply);
        if expected.is_empty() {
            assert!(items.is_empty(), "{tail}: {reply}");
        } else {
            assert!(items.contains(&expected), "{tail}: {reply}");
        }
        assert!(!items.contains(&"index()"), "{tail}: {reply}");
    }
    let reply = complete(
        &mut engine,
        &format!("{head}scan(2, tran¦spose())\n"),
        "tran",
        "spose",
    );
    assert!(inserts(&reply).contains(&"transpose()"), "{reply}");
    assert!(!inserts(&reply).contains(&"index()"), "{reply}");
    let reply = complete(
        &mut engine,
        &format!("{head}color([60], 0.25, se¦ed=7)\n"),
        "se",
        "ed",
    );
    assert_eq!(inserts(&reply), ["seed"]);
    let reply = complete(
        &mut engine,
        &format!("{head}color([60], 0.25, seed=7, se¦)\n"),
        "se",
        "",
    );
    assert!(inserts(&reply).is_empty(), "{reply}");

    let reply = complete(&mut engine, &format!("{head}color(¦)\n"), "", "");
    let source = format!("{head}color({})\n", inserts(&reply)[0]);
    let checked = request(
        &mut engine,
        &json!({
            "operation": "compile", "command": { "operation": "open", "source": source, "label": "completion.neu" },
        }),
    );
    assert_eq!(checked["status"], "compiled", "{checked}");
}

#[test]
fn declared_signatures_and_bindings_survive_incomplete_source() {
    let mut engine = Workbench::default();
    let source =
        "choice(flag: Bool) = if flag then 1 else 0\nlet palette = [60, 64, 67]\nlet broken =\n";
    let reply = complete(&mut engine, &format!("{source}result = choice(¦\n"), "", "");
    assert_eq!(inserts(&reply), ["true", "false"], "{reply}");
    assert!(reply["hint"].as_str().unwrap().contains("flag: Boolean"));
    let reply = complete(
        &mut engine,
        &format!("{source}voice mixed on default = \"60\" |> color(pa¦\n"),
        "pa",
        "",
    );
    assert_eq!(inserts(&reply), ["palette"], "{reply}");
    let reply = complete(
        &mut engine,
        "effect dial.write(Integer): Bool\nresult = perform dial.write(¦)\n",
        "",
        "",
    );
    assert!(
        reply["hint"].as_str().unwrap().contains("integer"),
        "{reply}"
    );
    let reply = complete(
        &mut engine,
        "shape(amount: Integer, alternate: Bool) = \"60\" |> transpose(a¦)\n",
        "a",
        "",
    );
    assert_eq!(inserts(&reply), ["amount"], "{reply}");
}

#[test]
fn dsp_effects_have_their_own_completions() {
    let mut engine = Workbench::default();
    for (marked, prefix, expected, hint) in [
        ("fx melody : de¦\n", "de", "delay", "insert"),
        ("send room : re¦\n", "re", "reverb", "send return"),
        (
            "fx melody : delay ti¦\n",
            "ti",
            "time_l_s = 0.375",
            "named parameters",
        ),
        (
            "fx melody : delay time=¦\n",
            "",
            "0.375",
            "left echo time in seconds",
        ),
        (
            "send room : reverb de¦\n",
            "de",
            "decay_s = 1.8",
            "decaying tail",
        ),
        (
            "instrument source = synth :pluck\nbus wet = source |> re¦\n",
            "re",
            "reverb()",
            "audio insert",
        ),
        (
            "instrument source = synth :pluck\nbus wet = source |> delay(¦)\n",
            "",
            "feedback = 0.4",
            "Repeat the audio",
        ),
        (
            "instrument source = synth :pluck\nbus fx_bus = source |> delay(mi¦)\n",
            "mi",
            "wet = 0.5",
            "Repeat the audio",
        ),
        (
            "voice melody on default = \"60\" |> delay(¦)\n",
            "",
            "1",
            "Editing amount",
        ),
    ] {
        let reply = complete(&mut engine, marked, prefix, "");
        assert!(inserts(&reply).contains(&expected), "{marked}: {reply}");
        assert!(
            reply["hint"].as_str().unwrap().contains(hint),
            "{marked}: {reply}"
        );
    }
    let reply = complete(
        &mut engine,
        "instrument source = synth :pluck\nbus wet = source |> delay(time=0.25, ti¦)\n",
        "ti",
        "",
    );
    assert_eq!(inserts(&reply), ["time_r_s = 0.5"], "{reply}");
}

fn render_audio(source: &str) -> Vec<f32> {
    let mut engine = Workbench::default();
    let compiled = request(
        &mut engine,
        &json!({
            "operation": "compile",
            "command": {"operation": "open", "label": "effects.neu", "source": source},
        }),
    );
    assert_eq!(compiled["status"], "compiled", "{compiled}");
    let rendered = request(
        &mut engine,
        &json!({"operation": "render", "sample_rate": 24000}),
    );
    assert_eq!(rendered["status"], "rendered", "{rendered}");
    assert_eq!(rendered["frames"], 48_000);
    let pcm = engine.audio();
    assert_eq!(pcm.len(), 96_000);
    assert!(pcm.iter().all(|sample| sample.is_finite()));
    pcm.to_vec()
}

fn peak_at(pcm: &[f32], first_ms: usize, last_ms: usize, channel: usize) -> f32 {
    pcm[first_ms * 48 + channel..last_ms * 48]
        .iter()
        .step_by(2)
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
}

#[test]
fn dsp_inserts_and_sends_render_stereo_audio() {
    let pulse = "@bpm 120\nvoice beat with kit :default = \"hh ~ ~ ~\"\n";
    let delay = "time_l_s=0.375 time_r_s=0.5 feedback=0 cross_feed=0 mix=1";
    let dry = render_audio(pulse);
    let insert = render_audio(&format!("{pulse}fx beat : delay {delay}\n"));
    let send = render_audio(&format!(
        "{pulse}send echo : delay {delay}\nsend beat -> echo amount=-6\n"
    ));
    assert!(peak_at(&dry, 2, 35, 0) > 0.001);
    assert!(
        peak_at(&insert, 2, 35, 0) < 1.0e-6,
        "a fully wet insert removes the dry hit"
    );
    assert!(
        peak_at(&send, 2, 35, 0) > 0.001,
        "a send leaves the dry hit audible"
    );
    for pcm in [&insert, &send] {
        assert!(
            peak_at(pcm, 377, 420, 0) > 0.001,
            "left echo follows its delay time"
        );
        assert!(
            peak_at(pcm, 377, 420, 1) < 1.0e-6,
            "right echo has not happened yet"
        );
        assert!(
            peak_at(pcm, 502, 545, 1) > 0.001,
            "right echo follows its delay time"
        );
    }
    let reverb = "decay_s=1.8 mix=1";
    let insert = render_audio(&format!("{pulse}fx beat : reverb {reverb}\n"));
    let send = render_audio(&format!(
        "{pulse}send room : reverb {reverb}\nsend beat -> room amount=-6\n"
    ));
    let quieter = render_audio(&format!(
        "{pulse}send room : reverb {reverb}\nsend beat -> room amount=-18\n"
    ));
    let dry_tail = peak_at(&dry, 220, 340, 0);
    assert!(peak_at(&insert, 220, 340, 0) > dry_tail + 1.0e-5);
    assert!(peak_at(&send, 220, 340, 0) > 3.8 * peak_at(&quieter, 220, 340, 0));
}

#[test]
fn projected_inserts_preserve_tails_without_leaking_between_drum_voices() {
    let pcm = render_audio(concat!(
        "@bpm 120\npercussion kit_source = kit :default\n",
        "bus echo = kit_source |> delay(time_l_s=0.75, time_r_s=0.75, feedback=0, cross_feed=0, wet=1)\n",
        "voice wet on echo = \"~ ~ ~ hh\"\nvoice dry on kit_source = \"hh ~ ~ ~\"\n",
    ));
    assert!(
        peak_at(&pcm, 2, 35, 0) > 0.001,
        "the dry voice keeps its attack"
    );
    assert!(
        peak_at(&pcm, 252, 295, 0) > 0.001,
        "an echo from the preceding cycle crosses the wrap"
    );
    assert!(
        peak_at(&pcm, 752, 795, 0) < 1.0e-6,
        "the dry voice does not enter the other voice's insert"
    );
    assert!(
        peak_at(&pcm, 1502, 1545, 0) < 1.0e-6,
        "the wet voice is fully delayed"
    );
}

#[test]
fn submix_sends_respect_pre_and_post_fader_taps() {
    let source = concat!(
        "@bpm 120\nvoice beat with kit :default = \"hh ~ ~ ~\"\n",
        "group drums submix { beat } volume -24\n",
        "send echo : delay time_l_s=0.375 time_r_s=0.5 feedback=0 cross_feed=0 mix=1\n",
    );
    let pre = render_audio(&format!("{source}send drums -> echo mode=pre\n"));
    let post = render_audio(&format!("{source}send drums -> echo mode=post\n"));
    assert!(peak_at(&post, 377, 420, 0) > 1.0e-5);
    assert!(peak_at(&pre, 377, 420, 0) > 15.0 * peak_at(&post, 377, 420, 0));
}

#[test]
fn the_workbench_effects_example_renders() {
    let pcm = render_audio(include_str!(
        "../../../examples/workbench/echoes-and-room.neu"
    ));
    assert!(peak_at(&pcm, 2, 35, 0) > 0.001);
    assert!(peak_at(&pcm, 1030, 1150, 0) > 0.001);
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
