//! Completions for built-in inserts and send returns.

use neume_dsl::syntax_completion::{CallSite, CallStyle};
use neume_dsp::automate::{
    AutomatableField, EFFECT_NAMES, effect_field_descriptor, effect_field_descriptors,
};
use neume_dsp::insert::InsertEffect;

use crate::{CompletionKind, Suggestion, arguments::ArgumentHints};

pub(super) fn suggestions(call: &CallSite, prefix: &str) -> Option<ArgumentHints> {
    match call.style {
        CallStyle::InsertName | CallStyle::SendName | CallStyle::BusStageName => {
            let items = EFFECT_NAMES
                .iter()
                .filter(|name| {
                    name.starts_with(prefix)
                        && (call.style == CallStyle::SendName
                            || InsertEffect::from_tag(name).is_some())
                })
                .map(|name| {
                    if call.style == CallStyle::BusStageName {
                        Suggestion::call(name, "Audio insert", effect_summary(name))
                    } else {
                        Suggestion::named(name, "Audio effect", effect_summary(name))
                    }
                })
                .collect();
            let (hint, fallback) = match call.style {
                CallStyle::BusStageName => (
                    "Choose a pattern transform or audio insert for this bus.",
                    Some(CompletionKind::Transform),
                ),
                CallStyle::SendName => ("Choose the effect for this send return.", None),
                _ => ("Choose an insert for this track.", None),
            };
            Some(ArgumentHints {
                items,
                hint: hint.into(),
                fallback,
            })
        }
        CallStyle::Insert | CallStyle::Send | CallStyle::BusStage => {
            if call.style != CallStyle::Send && InsertEffect::from_tag(&call.name).is_none() {
                return None;
            }
            Some(fields(call, prefix))
        }
        _ => None,
    }
}

fn fields(call: &CallSite, prefix: &str) -> ArgumentHints {
    let name = &call.name;
    let mut hint = format!("{name} · {} Supply named parameters.", effect_summary(name));
    let items = if let Some(key) = &call.keyword {
        effect_field_descriptor(name, key).map_or_else(Vec::new, |field| {
            let summary = describe(field);
            hint.push_str(&format!("\nEditing {key} · {summary}"));
            let mut values = Vec::new();
            for value in [field.default, field.range.0, field.range.1] {
                let value = value.to_string();
                if value.starts_with(prefix)
                    && !values.iter().any(|item: &Suggestion| item.insert == value)
                {
                    values.push(Suggestion::named(&value, "Argument value", &summary));
                }
            }
            values
        })
    } else {
        let already_supplied = call
            .used_keywords
            .iter()
            .filter_map(|key| effect_field_descriptor(name, key))
            .map(|field| field.name)
            .collect::<Vec<_>>();
        effect_field_descriptors(name)
            .into_iter()
            .flatten()
            .filter_map(|field| {
                // `mix` begins a pattern expression inside parentheses. Use its
                // DSP alias in bus calls so accepting a suggestion parses.
                let key = if call.style == CallStyle::BusStage && field.name == "mix" {
                    "wet"
                } else {
                    field.name
                };
                if already_supplied.contains(&field.name)
                    || !(key.starts_with(prefix) || field.name.starts_with(prefix))
                {
                    return None;
                }
                let template = if call.editing_key {
                    key.into()
                } else {
                    format!("{key} = {}", field.default)
                };
                let mut item = Suggestion::named(&template, "Effect parameter", describe(field));
                item.name = Some(key.into());
                Some(item)
            })
            .collect()
    };
    ArgumentHints {
        items,
        hint,
        fallback: None,
    }
}

fn effect_summary(name: &str) -> &'static str {
    match name {
        "reverb" => "Add room reflections and a decaying tail.",
        "delay" => "Repeat the audio with separate left and right delay times.",
        "compressor" => "Reduce dynamic range above a threshold.",
        "limiter" => "Catch peaks above a ceiling.",
        "saturator" => "Add harmonics through waveshaping.",
        "eq" | "eq_eight" | "eqeight" => "Adjust the gain of individual frequency bands.",
        "bit_crush" => "Reduce bit depth and sample rate.",
        "coarse_pitch" => "Shift the audio pitch.",
        "formant" => "Filter the audio through resonant formants.",
        _ => "Process the audio on this route.",
    }
}

fn describe(field: &AutomatableField) -> String {
    let purpose = match field.name {
        "feedback" => "Feed this share of each echo back into the delay.",
        "cross_feed" => "Feed echoes into the opposite stereo channel.",
        "time_l_s" => "Set the left echo time in seconds.",
        "time_r_s" => "Set the right echo time in seconds.",
        "decay_s" => "Set how long the reverb tail takes to decay, in seconds.",
        "predelay_ms" => "Set the wait before the reverb begins, in milliseconds.",
        "damping" => "Set how quickly high frequencies fade in the reverb tail.",
        "mix" => "Blend the dry signal and the processed audio.",
        _ => "Set this audio-effect parameter.",
    };
    format!(
        "{purpose} Range {}–{}. Default {}.",
        field.range.0, field.range.1, field.default
    )
}
