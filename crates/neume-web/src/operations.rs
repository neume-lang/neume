//! Descriptions for callable score operations and registered pattern transforms.

use crate::Suggestion;

pub(super) fn expression_operations(prefix: &str, top_level: bool) -> Vec<Suggestion> {
    let operations = [
        (
            "axis",
            "Name a finite set of positions, roles, or other coordinates.",
        ),
        ("index", "Choose a labelled position of a declared axis."),
        ("family", "Give each position of an axis a value."),
        (
            "index_map",
            "Map every position of one finite axis to a position of another.",
        ),
        (
            "reindex",
            "Read a family in the order given by an index map.",
        ),
        (
            "compose_maps",
            "Chain two index maps so one rearrangement follows the other.",
        ),
        (
            "tabulate",
            "Build a family by running a function at each axis position.",
        ),
        ("ordinal", "Read the zero-based position of an axis index."),
        (
            "degree_grid",
            "Turn an indexed family of degrees into a note pattern.",
        ),
        (
            "lens",
            "Pair a getter and a setter to focus on part of a musical structure.",
        ),
        (
            "field_lens",
            "Focus on a record field so you can read or change it independently.",
        ),
        (
            "compose_lenses",
            "Join two lenses to focus through a nested structure.",
        ),
        ("view", "Read the value at a lens's focus."),
        (
            "set",
            "Replace the focused value, preserving the structure around it.",
        ),
        ("over", "Apply a function to the focused value."),
        (
            "handle",
            "Supply a handler for the effects used by a computation.",
        ),
        (
            "mask",
            "Keep a handler from intercepting the selected effect requests.",
        ),
        (
            "handler",
            "Define reusable clauses that answer the operations of an effect.",
        ),
        (
            "foreign_handler",
            "Route typed requests through a host runtime provider.",
        ),
        (
            "compose_handlers",
            "Combine handlers so several layers can answer one computation.",
        ),
        (
            "resume",
            "Continue the suspended computation with the result supplied by this handler clause.",
        ),
        (
            "update",
            "Replace selected fields in a record while preserving the other fields.",
        ),
        (
            "focus",
            "Choose a structural component for a focused change.",
        ),
        ("context", "Supply the context a musical realization needs."),
        (
            "realize",
            "Turn a musical structure into the material a consumer can play.",
        ),
    ];
    operations
        .into_iter()
        .filter(|(name, _)| name.starts_with(prefix) && (*name != "axis" || top_level))
        .map(|(name, explanation)| Suggestion::call(name, "Operation", explanation))
        .collect()
}

pub(super) fn transform_explanation(name: &str) -> Option<&'static str> {
    Some(match name {
        "accent" => "Apply repeating velocity offsets across the pulse grid.",
        "approach" => "Add a tone that approaches a selected note from above or below.",
        "channel" => "Send the notes of this pattern on one MIDI channel.",
        "color" => "Replace some pitches with choices from a given collection.",
        "delay" => "Shift the pattern forward and leave space before it begins.",
        "density" => "Fill a chosen share of rhythmic grid positions with notes from a collection.",
        "euclid" => "Distribute a given number of hits as evenly as possible across a pulse cycle.",
        "fade_in" => "Bring the note velocities up gradually over a range of bars.",
        "fade_out" => "Lower note velocities gradually over a range of bars.",
        "ghost" => "Insert quiet hits at selected positions in every bar.",
        "grace" => "Place ornaments just before some of the main notes.",
        "humanize" => "Vary note timing and velocity using the score's random stream.",
        "laya" => "Change density by a rhythmic ratio without changing the cycle duration.",
        "mode_walk" => "Walk through a directional modal frame and keep the source rhythm.",
        "noise" => "Add controlled random variation to timing, pitch, or velocity.",
        "note_walk" => "Generate a bounded pitch walk over the source rhythm.",
        "octave" => "Move the whole pattern by a number of octaves.",
        "onsets" => "Generate notes from a mask of occupied and empty positions.",
        "ornament" => "Expand the notes of the pattern with a named ornament family.",
        "phrase" => "Shape the velocities of a passage with a dynamic contour.",
        "punctuate" => "Place punctuation strokes at the specified phases of each cycle.",
        "push_pull" => "Move events at selected grid positions slightly earlier or later.",
        "quantize" => "Fit pitches to the ascending or descending degrees of a modal frame.",
        "repeat" => "Place a number of copies of the pattern end to end.",
        "role" => "Derive an interlocking ensemble part across the active cycle.",
        "row" => "Set the pitch order from a degree series over the pattern's rhythm.",
        "series" => "Transform the ordered pitch-class series carried by the pattern.",
        "strip" => "Remove the notes in a range of bars.",
        "swing" => "Displace alternating subdivisions to change the feel of the pulse.",
        "transition" => "Assign this voice a role in a coordinated structural transition.",
        "transpose" => "Shift every note by the given number of semitones.",
        "velocity_arc" => "Shape a rise and fall in note velocity across a passage.",
        "vinyl_drift" => "Give the pattern small pitch and timing fluctuations.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_registered_transform_has_an_explanation() {
        let root = neume_standard::standard().unwrap();
        for name in root.transform_registry().registered_names() {
            assert!(
                super::transform_explanation(name.as_str()).is_some(),
                "missing explanation for {}",
                name.as_str()
            );
        }
    }
}
