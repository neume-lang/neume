//! Composer-facing text for the grammar's literal completions.

use neume_dsl::syntax_completion::syntax_lookahead;

use crate::Suggestion;

#[derive(Default)]
pub(super) struct SyntaxSuggestions {
    pub(crate) items: Vec<Suggestion>,
    pub(crate) expression: bool,
}

pub(super) fn suggestions(source: &str, start: usize, prefix: &str) -> SyntaxSuggestions {
    let expected = syntax_lookahead(source, start);
    let line = source
        .get(..start)
        .and_then(|source| source.rsplit('\n').next())
        .unwrap_or_default()
        .trim_start();
    // Qualified identifiers reduce in many forms that share a parse
    // state. Once a use path has closed, offer only its import clauses.
    let words: Vec<_> = line.split_whitespace().collect();
    let import_options: Option<&[_]> = match words.as_slice() {
        ["use", _] => Some(&["as", "exposing"]),
        ["use", _, "as", _] => Some(&["exposing"]),
        _ => None,
    };
    if let Some(options) = import_options {
        return SyntaxSuggestions {
            items: options
                .iter()
                .filter(|token| token.starts_with(prefix))
                .map(|token| Suggestion::named(token, "Syntax", meaning(token)))
                .collect(),
            expression: false,
        };
    }
    let expression = expected.literals.contains(&"if") && expected.classes.contains(&"identifier");
    let mut entries = Vec::new();
    if expression {
        entries.extend(
            [
                ("true", "Use the Boolean value true."),
                ("false", "Use the Boolean value false."),
            ]
            .into_iter()
            .filter(|(name, _)| name.starts_with(prefix))
            .map(|(name, summary)| Suggestion::named(name, "Value", summary)),
        );
    }
    if line.contains(':')
        && expected.classes.contains(&"identifier")
        && expected.literals.contains(&"{")
        && expected.literals.contains(&"<")
        && !expected.literals.contains(&"if")
    {
        entries.extend(
            TYPES
                .iter()
                .filter(|(name, _)| name.starts_with(prefix))
                .map(|(name, summary)| Suggestion::named(name, "Type", *summary)),
        );
    }
    entries.extend(
        samples(line, &expected.classes)
            .iter()
            .filter(|(spelling, _)| spelling.starts_with(prefix))
            .map(|(spelling, summary)| Suggestion::named(spelling, "Value", *summary)),
    );
    entries.extend(
        expected
            .literals
            .into_iter()
            .filter(|token| token.starts_with(prefix))
            .map(|token| {
                let kind = if token.starts_with('@') && token.len() > 1 {
                    "Directive"
                } else if token.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    "Syntax"
                } else {
                    "Operator"
                };
                Suggestion::named(token, kind, meaning(token))
            }),
    );
    SyntaxSuggestions {
        items: entries,
        expression,
    }
}

const TYPES: &[(&str, &str)] = &[
    (
        "Axis",
        "The finite positions or labels available on an axis.",
    ),
    ("Bool", "A true or false condition."),
    (
        "Constraint",
        "A condition on the musical structure being realized.",
    ),
    (
        "Family",
        "A fixed collection of entries of one type, indexed by a named axis.",
    ),
    (
        "FamilyBy",
        "A fixed collection whose entry type can vary with the axis position.",
    ),
    (
        "Function",
        "The parameter and result types of a function, with an optional effect row.",
    ),
    ("Index", "One position on a declared axis."),
    (
        "IndexMap",
        "A total map from the positions of one axis to positions of another.",
    ),
    (
        "Integer",
        "A whole number, such as a relative interval or a cycle count.",
    ),
    (
        "Lens",
        "A read and write focus on one part of a larger musical structure.",
    ),
    (
        "List",
        "A variable-length list of entries that share a type.",
    ),
    (
        "Pattern",
        "A playable pattern prepared in a voice's time and tuning context.",
    ),
    ("Policy", "A rule for selecting a realization."),
    (
        "RealizationRequest",
        "A request that pairs a structure with rules for turning it into performed material.",
    ),
    (
        "Realizer",
        "A function that turns a structural value into another representation.",
    ),
    ("String", "Text, including display names or paths."),
    (
        "Symbol",
        "A registry name or label, written with a leading colon.",
    ),
    (
        "Transform",
        "A typed change from one pattern or structural sort to another.",
    ),
    (
        "Tuple",
        "A fixed sequence of fields that can have different types.",
    ),
    (
        "Unit",
        "The single result of an operation that returns no information.",
    ),
];

fn samples(line: &str, classes: &[&str]) -> &'static [(&'static str, &'static str)] {
    match line.trim_end() {
        "@bpm" => &[("120", "Set a starting tempo of 120 beats per minute.")],
        "@bars" => &[("1", "Set the arrangement length to one bar.")],
        "@ppq" => &[("480", "Use 480 ticks per quarter note.")],
        "@seed" => &[("1", "Use seed 1 for repeatable generated choices.")],
        "@swing" => &[(
            "0.57",
            "Shift every other subdivision to give the pulse a swing feel.",
        )],
        "@meter" => &[
            ("4/4", "Count four quarter-note pulses per bar."),
            (
                "2+2+3/8",
                "Group seven eighth-note pulses as two, two, and three.",
            ),
            ("6/8", "Count six eighth-note pulses per bar."),
        ],
        _ if classes.contains(&"integer") => {
            &[("1", "Use one as the count, position, or quantity.")]
        }
        _ if classes.contains(&"float") => &[("0.5", "Use one half as a fractional value.")],
        _ => &[],
    }
}

fn meaning(token: &str) -> &'static str {
    match token {
        "@album" => "Give the score an album name in its metadata.",
        "@bars" => "Set the length of the arrangement in bars.",
        "@bpm" => "Set the initial tempo in beats per minute.",
        "@click" => "Turn the metronome on or off and set its sound.",
        "@composer" => "Credit the composer in the score metadata.",
        "@count-in" => "Count a number of bars before playback begins.",
        "@cycle" => "Choose the rhythmic cycle that describes grouped pulses and downbeats.",
        "@key" => "Set the key for the score's tonal context.",
        "@meter" => "Set the time signature, with optional additive groups such as 2+2+3/8.",
        "@midi-clock" => "Choose a MIDI clock role or configure clock synchronisation.",
        "@on_compile" => "Run a hook when the score is compiled.",
        "@on_export" => "Run a hook when the score is exported.",
        "@on_load" => "Run a hook when the score is loaded.",
        "@on_save" => "Run a hook when the score is saved.",
        "@ppq" => "Set the tick resolution in pulses per quarter note.",
        "@root" => "Set the reference pitch for relative degrees.",
        "@scale" => "Choose the modal frame used to resolve degree patterns.",
        "@seed" => "Make generated choices repeatable from a given seed.",
        "@swing" => "Shift alternating subdivisions to change their timing.",
        "@tempo" => "Describe a tempo ramp at the beginning of the score.",
        "@title" => "Give the score a title.",
        "@tuning" => "Choose the pitch table used to tune the score.",
        "all" => "Select all available voices or items.",
        "album" => "Collect a set of scores as an album.",
        "arc" => "Shape a change between two points with a continuous curve.",
        "as" => "Give the imported package, module, or role a local name.",
        "at" => "Pin a change or quoted phrase to a position in time.",
        "audio" => "Route sound through an audio endpoint.",
        "automate" => "Drive a parameter along a continuous curve over time.",
        "backjump" => "Let a solver skip back to the variable that caused a conflict.",
        "bars" | "bar" => "Read the preceding count or position in bars.",
        "bounds" => "Set the limits of the interval walk.",
        "branch" => "Explore another realization of an effectful computation.",
        "bus" => "Declare a destination for voices, sends, and processing.",
        "cc" => "Select a MIDI Control Change input or filter.",
        "chain" => "Build a realization over several levels of detail.",
        "channel" => "Select the MIDI channel to receive or filter.",
        "check" => "Check a lens or handler law against a collection of examples.",
        "clamp" => "Stop a walk at its bounds when a step would leave them.",
        "clap" | "vst3" => "Route sound through a hosted audio plug-in.",
        "click" => "Choose whether the section has a metronome pulse.",
        "command" => "Route an input event to an application command.",
        "commit" => "Keep the chosen result of an effectful branch.",
        "complement" => "Keep the information a structural transform would otherwise leave out.",
        "condition" => "Restrict a distribution to outcomes that pass a predicate.",
        "constraint" => "Declare a condition the realization solver must satisfy.",
        "contour" => "Score candidates according to their directional pitch shape.",
        "control_protocol" => "Describe how the performance surface sends control messages.",
        "controls" => "List the parameters this macro moves together.",
        "cue" => "Name a trigger for a live change or associate a response with that trigger.",
        "curve" => "Choose the shape of the interpolation.",
        "cv" => "Connect a control-voltage route or calibrate an input range.",
        "cycle" | "cycles" | "gongans" => "Specify time in repeating cycles rather than bars.",
        "device" => "Declare or address an external device.",
        "dist" => "Write a discrete distribution of values and weights.",
        "do" => "Sequence computations and bind the results needed by later steps.",
        "downbeat" => "Apply a pending performance change on the next cycle boundary.",
        "draw" => "Sample a value from a distribution.",
        "each" => "Apply the elaboration separately to each slot.",
        "effect" => "Declare a typed operation, or name an effect law.",
        "elaborate" => "Turn a coarser structural plan into a finer level of detail.",
        "else" => "Write the branch that runs when the condition is false.",
        "empty" => "Use a sieve that admits no positions.",
        "env" => "Use an envelope or follow changes in another signal.",
        "every" => "Set the interval between successive steps of a walk.",
        "explore" => "Choose how the solver searches alternatives.",
        "export" | "exports" | "exposing" => {
            "Name the members made available across this module or package boundary."
        }
        "extends" => "Reuse definitions from another module.",
        "false" | "true" => "Supply a Boolean value.",
        "field" => "Set a sieve against a structural field.",
        "fn" => "Write a function value with parameters and a result expression.",
        "follow" => "Track the level of another bus or voice as a control signal.",
        "forever" => "Repeat this loop until it is stopped.",
        "free" => "Let the section run without a fixed bar or cycle count.",
        "from" | "to" => "Set an endpoint of the source range or trajectory.",
        "full" => "Use a sieve that admits every position.",
        "fx" => "Declare an audio effect on a bus or send.",
        "group" => "Collect voices or buses under shared mix controls.",
        "handler" => "Say how a computation should respond to its effects.",
        "hold" | "press" | "release" => "Choose which controller gesture triggers the rule.",
        "horizon" => "Set how far ahead a live realization may search.",
        "if" => "Choose a result based on a condition, or guard a match arm.",
        "import" => "Bring a local module or source file into scope.",
        "improv" => "Declare a live improvisation block with an optional state and handler.",
        "in" => "Continue with the body where the preceding binding or instance is available.",
        "input" => "Name an external source of live events.",
        "instance" => "Create a scoped identity for a typed effect.",
        "instrument" | "percussion" => "Declare a playable pitched or percussion sound source.",
        "intensity" => "Set the intensity of this section.",
        "interaction" => "Give ensemble interactions a role in the realization objective.",
        "into" => "Send the quoted material to another place in the composition.",
        "kernel" => "Select the process that generates live material.",
        "kit" => "Give a voice a drum kit.",
        "lacks" => "Require that the open part of the effect row excludes these instances.",
        "launch" => "Launch material on a track in the live session.",
        "law" => "Declare an equation for an effect or ask a handler to satisfy it.",
        "layout" | "caps" => "Describe the controls and physical layout of a device surface.",
        "lens" => "Check the read and replacement laws of a compositional lens.",
        "let" => "Name a value for reuse in the surrounding score or expression.",
        "level" => "Declare one level in a structural realization chain.",
        "lfo" => "Use a repeating control oscillator to modulate a parameter.",
        "live" => "Use the live search mode when realizing the plan.",
        "loop" => "Repeat a musical phrase or a group of voices.",
        "macro" => "Declare a reusable control that can change several musical parameters.",
        "mapping" => "Translate an input gesture into one or more actions.",
        "markov" => "Describe transitions between states for a generative phrase.",
        "master" | "slave" => "Choose whether the session sends MIDI clock or follows it.",
        "match" => "Choose a branch by inspecting or unpacking a value.",
        "max_pitch" => "Set an upper pitch limit on the steered pattern.",
        "midi" => "Use a MIDI endpoint for the input or route.",
        "minimize" | "optimize" => "Choose the criterion the realization search tries to improve.",
        "mix" => "Combine several distributions or musical choices.",
        "mod" => "Declare a modulation connection between controls.",
        "module" => "Group names and patterns into a module or apply a module functor.",
        "ms" | "offset-ms" => "Express a timing value in milliseconds.",
        "mute" | "unmute" | "solo" => "Control which parts you hear in the group or scene.",
        "nearest" => "Try solver values close to the specified anchor first.",
        "note" => "Filter the incoming stream to MIDI note events.",
        "on" | "off" => "Choose a route, trigger, or enabled state at this position.",
        "order" => "Set how many prior states the Markov process considers.",
        "osc" => "Connect to an Open Sound Control destination.",
        "over" => "Provide a time span or the collection of examples to evaluate.",
        "pan" | "volume" => "Set a mix position or level for the group.",
        "param" => "Bind a named parameter to an externally controllable value.",
        "pattern" => "Write a rhythmic pattern, which can contain several bars of mini-notation.",
        "perform" => "Request a typed operation from the current handler.",
        "phrase" | "tick" => "Select musical material by phrase or tick position.",
        "plan" => "Name or inspect the structural plan being realized.",
        "pll-bandwidth" => "Set how quickly the clock follower responds to changes.",
        "plugin" | "preset" => "Choose the hosted plug-in or a saved state.",
        "post" => "Apply the following operation after the realization.",
        "probability" | "random" | "weighted_choice" => {
            "Choose among outcomes using the score's stochastic stream."
        }
        "quote" => "Reuse already composed material at another place in the score.",
        "ramp" => "Move continuously towards a new tempo.",
        "recipe" => "Choose a reusable musical recipe.",
        "record" => "Declare named fields for a structured musical value.",
        "reflect" => "Bounce a walk back inside its allowed bounds.",
        "rhythm" => "Turn the selected sieve positions into rhythmic onsets.",
        "role" | "roles" => {
            "Bind voices to ensemble roles or derive voices from their role assignment."
        }
        "route" => "Connect a named input event to a performance action or bus.",
        "scene" => "Store or recall a coordinated change across live parts.",
        "section" => "Group voices within a passage of the composition.",
        "seed" => "Give this process a repeatable source of random choices.",
        "send" | "submix" => "Combine or distribute audio through another mix path.",
        "send-transport" => "Choose whether MIDI clock sends transport messages as well as pulses.",
        "sieve" => "Select positions by combining repeating modular constraints.",
        "signature" => "Declare the members and types a module must provide.",
        "slots" => "Set how many positions the realization will fill.",
        "solve" | "solver" => {
            "Fill a musical structure subject to constraints and a search policy."
        }
        "state" => "Give the live process a value it can carry forward.",
        "steer" => "Apply an objective to guide a musical realization.",
        "step" | "steps" => "Give the generative process a step or a number of steps.",
        "strategy" => "Choose how to search for or select a realization.",
        "stream" | "unfold" => "Produce a succession of states from a generative process.",
        "surface" => "Describe a hardware controller's control layout.",
        "synth" => "Assign the voice to a built-in synthesizer.",
        "target" => "Name the property or value the objective works towards.",
        "temper" => "Adjust how sharply the distribution favours high-weight outcomes.",
        "tempo" => "Describe a tempo change at a particular bar.",
        "then" => "Write the result to use when the condition is true.",
        "theory" => "Choose the musical model for an axis of the score.",
        "track" => "Select the live session track.",
        "transform" => "Name a reusable change to a pattern or musical structure.",
        "trigger" => "Start a response when the source event occurs.",
        "use" => "Import a typed package of musical operations or structures.",
        "using" => "Select the function, handler, or policy that implements this declaration.",
        "val" | "var" => "Choose the value order or variable order of the solver.",
        "variant" => "Make a tagged value that can carry a payload.",
        "voice" | "voices" => "Define or select an independent part of the score.",
        "walk" => "Build a line by stepping through an interval space.",
        "weight" => "Set how much this objective contributes to the result.",
        "where" => "Begin the scoped definitions or constraints for this construct.",
        "with" => "Supply a target, implementation, or match cases for the preceding form.",
        "yield" => "Return a value from a sequence of computations.",
        "zoom" => "Apply edits within a chosen region or view of the score.",
        "|>" => "Apply a transform to the pattern or value on the left.",
        ">>" => "Place patterns or transformations in sequence.",
        "||" => "Place patterns in parallel or combine Boolean alternatives.",
        "&&" | "&" => "Require both conditions or intersect the sieve positions.",
        "|" => "Add a row tail or take the union of sieve positions.",
        "↦" => "Map a source form to its result in a structural transform.",
        "->" | "=>" => "Introduce the result of a handler, match arm, function, or route.",
        ":=" | "=" => "Bind a name or assign the next value in this form.",
        "==" | "!=" => "Compare the values for equality or inequality.",
        "<" | ">" | "<=" | ">=" => "Compare values or delimit the cases of a variant type.",
        "+" | "-" | "*" | "/" => "Combine numeric or interval values with this operation.",
        "!" => "Negate a Boolean or mark the effects on a type signature.",
        ".." => "Set the start and end of a range.",
        "." => "Select a member of the preceding name or value.",
        "?" => "Leave a typed hole so the compiler can tell you what fits here.",
        "_" => "Match a value without binding it.",
        "~" => "Take the complement of a sieve.",
        ":" => "Separate a name from its declared type or associated value.",
        ";" | "," => "Separate the items of this form.",
        "(" | ")" => "Delimit arguments, parameters, or a grouped expression.",
        "[" | "]" => "Delimit a list, type arguments, or a sequence of patterns.",
        "{" | "}" => "Delimit record fields, effect rows, or a block written with braces.",
        "\"" => "Delimit a rhythm and pitch pattern written in mini-notation.",
        "'" => "Delimit a name or other text value.",
        "@" => "Introduce an attribute or the phase of a modular sieve.",
        "by" => "Give the operation its rule or adjustment amount.",
        "for" => "Set how long the process runs.",
        "of" => "Name the source or material that fills the slots.",
        _ => "Continue the current grammatical form with this token.",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::meaning;

    #[test]
    fn every_literal_in_the_current_grammar_has_an_explanation() {
        let grammar: Value =
            serde_json::from_str(include_str!("../../neume-grammar/src/grammar.json")).unwrap();
        let mut stack: Vec<_> = grammar["rules"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(name, _)| !matches!(name.as_str(), "line_comment" | "block_comment"))
            .map(|(_, rule)| rule)
            .collect();
        while let Some(value) = stack.pop() {
            match value {
                Value::Array(children) => stack.extend(children),
                Value::Object(children) => {
                    if value["type"] == "STRING" {
                        let spelling = value["value"].as_str().unwrap();
                        assert_ne!(meaning(spelling), meaning("unknown"), "{spelling}");
                    }
                    stack.extend(children.values());
                }
                _ => {}
            }
        }
    }
}
