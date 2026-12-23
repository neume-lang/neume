//! Shared Neume score compilation and bounded audio previews for the browser.

mod arguments;
mod effects;
mod operations;
mod preview;
mod preview_mix;
mod score_names;
mod syntax;

use std::collections::BTreeMap;

use neume_app::completion::{
    ApplicabilityRecord, SourceCompletionContext, contextual_completion_response,
};
use neume_app::document::{CompiledRevision, MAX_SOURCE_BYTES};
use neume_app::source_document::{
    ApplicationDocument, ApplicationDocumentSnapshot, DocumentCommand,
};
use neume_core::{Event, Ticks};
use neume_dsl::syntax_completion::{call_at_cursor, completion_program};
use neume_dsl::{Program, Schedule, Stmt, diagnostic::Diagnostic, parse};
use serde::{Deserialize, Serialize};

#[cfg(target_family = "wasm")]
mod wasm;

const MAX_REQUEST_BYTES: usize = 6 * MAX_SOURCE_BYTES + 4096;

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Compile {
        command: DocumentCommand,
    },
    Render {
        sample_rate: u32,
        #[serde(default)]
        live: bool,
    },
    QueuePlayback {
        revision: u64,
    },
    Sounding {
        revision: u64,
    },
    StopPlayback,
    Complete {
        prefix: String,
        source: String,
        cursor: usize,
        #[serde(default)]
        start: Option<usize>,
        #[serde(default)]
        end: Option<usize>,
        context: CompletionKind,
    },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CompletionKind {
    MixTarget,
    Syntax,
    Expression,
    Transform,
    Package,
    Preset,
    Kit,
    KitStroke,
    KitPreset,
    Scale,
    Cycle,
    Tuning,
    Bus,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Response {
    Compiled {
        document: ApplicationDocumentSnapshot,
        voices: usize,
        phrase: Option<Phrase>,
    },
    Rejected {
        document: ApplicationDocumentSnapshot,
        message: String,
    },
    Rendered {
        revision: u64,
        sample_rate: u32,
        frames: usize,
        grid: preview::LaunchGrid,
        #[serde(skip_serializing_if = "Option::is_none")]
        mix: Option<preview_mix::MixPlan>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mix_notice: Option<&'static str>,
    },
    Queued,
    Sounding,
    Stopped,
    Completions {
        items: Vec<Suggestion>,
    },
    ArgumentCompletions {
        items: Vec<Suggestion>,
        hint: String,
    },
    Error {
        message: String,
    },
}

#[derive(Serialize)]
struct Phrase {
    bpm: f64,
    ticks: Ticks,
    tracks: Vec<PhraseTrack>,
}

#[derive(Serialize)]
struct PhraseTrack {
    voice: String,
    notes: Vec<(Ticks, Ticks, u8)>,
}

impl Phrase {
    fn from_schedule(score: &Schedule) -> Self {
        let ticks = score
            .voices
            .values()
            .map(neume_core::Pattern::duration_ticks)
            .max()
            .unwrap_or(0)
            .max(score.cycle.cycle_ticks());
        let tracks = score
            .voices
            .iter()
            .take(6)
            .map(|(voice, pattern)| PhraseTrack {
                voice: voice.clone(),
                notes: pattern
                    .events()
                    .iter()
                    .take(64)
                    .map(|note| (note.start_tick(), note.end_tick(), note.pitch()))
                    .collect(),
            })
            .collect();
        Self {
            bpm: score.bpm,
            ticks,
            tracks,
        }
    }
}

#[derive(Serialize)]
struct Suggestion {
    insert: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(rename = "caretBack", skip_serializing_if = "Option::is_none")]
    caret_back: Option<usize>,
    import: Option<String>,
    kind: String,
    summary: String,
    detail: String,
}

impl Suggestion {
    fn named(insert: &str, kind: &str, summary: impl Into<String>) -> Self {
        Self {
            insert: insert.into(),
            name: None,
            caret_back: None,
            import: None,
            kind: kind.into(),
            summary: summary.into(),
            detail: String::new(),
        }
    }

    fn call(name: &str, kind: &str, summary: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            caret_back: Some(1),
            ..Self::named(&format!("{name}()"), kind, summary)
        }
    }
}

impl Response {
    fn error(message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
        }
    }
}

struct PreparedScore {
    revision: CompiledRevision,
    program: Program,
    schedule: Schedule,
}

/// A source session with the last accepted schedule and rendered stereo preview.
#[derive(Default)]
pub struct Workbench {
    document: ApplicationDocument,
    prepared: Option<PreparedScore>,
    audio: Vec<f32>,
}

impl Workbench {
    /// Run a bounded worker command and return a UTF-8 JSON response.
    pub fn dispatch(&mut self, input: &[u8]) -> Vec<u8> {
        let response = if input.len() > MAX_REQUEST_BYTES {
            Response::error("The source command exceeds the compiler's size limit.")
        } else {
            match serde_json::from_slice(input) {
                Ok(command) => self.handle(command),
                Err(error) => Response::error(error.to_string()),
            }
        };
        serde_json::to_vec(&response).expect("workbench responses are serializable")
    }

    /// Read the last render as interleaved stereo, one loop per active track for a live mix.
    pub fn audio(&self) -> &[f32] {
        &self.audio
    }

    fn handle(&mut self, command: Request) -> Response {
        match command {
            Request::Compile { command } => self.compile(command),
            Request::Render { sample_rate, live } => self.render(sample_rate, live),
            Request::QueuePlayback { revision } => self.queue_playback(revision),
            Request::Sounding { revision } => self.sounding(revision),
            Request::StopPlayback => {
                self.document.stop_playback();
                Response::Stopped
            }
            Request::Complete {
                prefix,
                source,
                cursor,
                start,
                end,
                context,
            } => self.complete(&prefix, &source, cursor, start, end, context),
        }
    }

    fn compile(&mut self, command: DocumentCommand) -> Response {
        let draft = match self.document.start_compile(command) {
            Ok(Some(draft)) => draft,
            Ok(None) => return self.compiled_view(),
            Err(error) => return Response::error(error.to_string()),
        };
        let root = match neume_standard::standard() {
            Ok(root) => root,
            Err(error) => return Response::error(error.to_string()),
        };
        let source = draft.text();
        let label = draft.label();
        let result = parse(source)
            .map_err(|error| Box::new(Diagnostic::from_walk_error(&error, source, label)))
            .and_then(|program| {
                let schedule = root.schedule(&program).map_err(|error| {
                    Box::new(Diagnostic::from_schedule_error(
                        &error,
                        Some(&program),
                        source,
                        label,
                    ))
                })?;
                Ok((program, schedule))
            });
        let (program, schedule) = match result {
            Ok(compiled) => compiled,
            Err(diagnostic) => {
                let message = diagnostic.render();
                self.document.reject_compile(&draft, Some(*diagnostic));
                return Response::Rejected {
                    document: self.document.snapshot(0),
                    message,
                };
            }
        };
        match self.document.retain_compiled(draft) {
            Ok(revision) => {
                self.prepared = Some(PreparedScore {
                    revision,
                    program,
                    schedule,
                });
                self.compiled_view()
            }
            Err(error) => Response::error(error.to_string()),
        }
    }

    fn compiled_view(&self) -> Response {
        Response::Compiled {
            document: self.document.snapshot(0),
            voices: self
                .prepared
                .as_ref()
                .map_or(0, |score| score.schedule.voices.len()),
            phrase: self
                .prepared
                .as_ref()
                .map(|score| Phrase::from_schedule(&score.schedule)),
        }
    }

    fn render(&mut self, sample_rate: u32, live: bool) -> Response {
        let Some(prepared) = &self.prepared else {
            return Response::error("Check a score before pressing Play.");
        };
        match preview::render(&prepared.program, &prepared.schedule, sample_rate, live) {
            Ok(rendered) => {
                self.audio = rendered.samples;
                Response::Rendered {
                    revision: prepared.revision.document().get(),
                    sample_rate,
                    frames: rendered.frames,
                    mix: rendered.mix,
                    mix_notice: rendered.mix_notice,
                    grid: rendered.grid,
                }
            }
            Err(error) => Response::error(error),
        }
    }

    fn queue_playback(&mut self, revision: u64) -> Response {
        let Some(prepared) = self
            .prepared
            .as_ref()
            .filter(|score| score.revision.document().get() == revision)
        else {
            return Response::error("That source revision is no longer ready to start.");
        };
        match self.document.queue_playback(prepared.revision) {
            Ok(()) => Response::Queued,
            Err(error) => Response::error(error.to_string()),
        }
    }

    fn sounding(&mut self, revision: u64) -> Response {
        match self.document.confirm_playback(revision) {
            Ok(()) => Response::Sounding,
            Err(error) => Response::error(error.to_string()),
        }
    }

    fn complete(
        &self,
        prefix: &str,
        source: &str,
        cursor: usize,
        start: Option<usize>,
        end: Option<usize>,
        context: CompletionKind,
    ) -> Response {
        if source.len() > MAX_SOURCE_BYTES || !source.is_char_boundary(cursor) {
            return Response::error("The completion request is outside the source.");
        }
        let names: Option<Vec<_>> = match context {
            CompletionKind::Preset => Some(
                neume_synth::presets::names()
                    .iter()
                    .filter(|name| name.starts_with(prefix))
                    .map(|name| {
                        Suggestion::named(name, "Synth preset", preview::preset_summary(name))
                    })
                    .collect(),
            ),
            CompletionKind::Kit => Some(
                "default"
                    .starts_with(prefix)
                    .then(|| {
                        Suggestion::named(
                            "default",
                            "Drum kit",
                            "Use the built-in General MIDI kit. Play strokes such as bd for kick, sd for snare, and hh for closed hi-hat.",
                        )
                    })
                    .into_iter()
                    .collect(),
            ),
            CompletionKind::KitStroke => Some(
                neume_dsl::mini::tidal_drum_names()
                    .into_iter()
                    .filter(|name| name.starts_with(prefix))
                    .map(|name| Suggestion::named(name, "Drum stroke", "Remap this stroke in the kit."))
                    .collect(),
            ),
            CompletionKind::KitPreset => Some(
                neume_synth::presets::names()
                    .iter()
                    .filter(|name| name.starts_with(prefix))
                    .filter(|name| neume_synth::presets::drum_kind(name).is_some())
                    .map(|name| Suggestion::named(name, "Drum sound", preview::preset_summary(name)))
                    .collect(),
            ),
            CompletionKind::Scale => {
                let mut frames: BTreeMap<_, _> = neume_genres::MODAL_FRAMES
                    .iter()
                    .map(|(&name, frame)| (name, frame))
                    .collect();
                frames.extend([("major", frames["ionian"]), ("minor", frames["aeolian"])]);
                frames.extend(neume_genres::PITCH_RECIPES.keys().filter_map(|&recipe| {
                    neume_genres::modal_frame_for_recipe(recipe).map(|frame| (recipe, frame))
                }));
                Some(
                    frames
                        .into_iter()
                        .filter(|(name, _)| name.starts_with(prefix))
                        .map(|(name, frame)| {
                            let direction = if frame.ascent == frame.descent {
                                format!("{} degrees", frame.ascent.len())
                            } else {
                                format!(
                                    "{} degrees ascending and {} descending",
                                    frame.ascent.len(), frame.descent.len()
                                )
                            };
                            let mut suggestion = Suggestion::named(
                                name,
                                "Scale",
                                format!("Resolve degree patterns through the {} modal frame with {direction}.", frame.name),
                            );
                            suggestion.detail = format!("Pitch table: {}", frame.tuning);
                            suggestion
                        })
                        .collect(),
                )
            }
            CompletionKind::Tuning => Some(
                neume_synth::BUILTIN_TUNING_NAMES
                    .iter()
                    .filter(|name| name.starts_with(prefix))
                    .map(|name| {
                        let table = neume_synth::TuningTable::named(name)
                            .expect("built-in tuning keys resolve to tables");
                        Suggestion::named(
                            name,
                            "Tuning",
                            format!(
                                "Play through the {name} tuning with {} pitches per period.",
                                table.cents.len(),
                            ),
                        )
                    })
                    .collect(),
            ),
            CompletionKind::Cycle => Some(
                neume_genres::RHYTHM_RECIPES
                    .keys()
                    .copied()
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .filter(|name| name.starts_with(prefix))
                    .filter_map(|name| {
                        let (cycle, unit) = neume_recipe::cycle_form_from_rhythm_recipe_at_ppq(
                            name,
                            neume_dsl::DEFAULT_PPQ,
                        )
                        .ok()?;
                        let groups = cycle
                            .groups()
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join("+");
                        Some(Suggestion::named(
                            name,
                            "Rhythmic cycle",
                            format!(
                                "Group the pulses of each cycle as {groups} at 1/{unit} per pulse.",
                            ),
                        ))
                    })
                    .collect(),
            ),
            _ => None,
        };
        if let Some(items) = names {
            return Response::Completions { items };
        }
        let syntax = start
            .filter(|&start| start <= cursor)
            .map_or_else(syntax::SyntaxSuggestions::default, |start| {
                syntax::suggestions(source, start, prefix)
            });
        let mut syntax_items = syntax.items;
        let mut context = if syntax.expression && matches!(context, CompletionKind::Syntax) {
            CompletionKind::Expression
        } else {
            context
        };
        let line = start
            .and_then(|start| source.get(..start))
            .and_then(|text| text.rsplit('\n').next())
            .unwrap_or_default();
        let reference = score_names::reference(line);
        if matches!(context, CompletionKind::MixTarget) {
            let mut items = Vec::new();
            if let Some(program) = completion_program(source) {
                items = score_names::mix_targets(&program, prefix);
                if let Some(reference) = reference {
                    items.extend(score_names::suggestions(&program, reference, prefix));
                }
            }
            items.append(&mut syntax_items);
            return Response::Completions { items };
        }
        let call = start
            .filter(|&start| start <= cursor)
            .and_then(|start| call_at_cursor(source, start, end.unwrap_or(cursor)));
        if matches!(context, CompletionKind::Syntax) && reference.is_none() && call.is_none() {
            return Response::Completions {
                items: syntax_items,
            };
        }
        let root = match neume_standard::standard() {
            Ok(root) => root,
            Err(error) => return Response::error(error.to_string()),
        };
        if matches!(context, CompletionKind::Package) {
            let items = root.packages().projection().packages.into_iter()
                .filter(|package| package.id.starts_with(prefix)).take(12)
                .map(|package| {
                    let summary = format!("Import {} public components, including its musical constructors and transforms.", package.components.len());
                    Suggestion::named(&package.id, "Package", summary)
                })
                .collect();
            return Response::Completions { items };
        }
        if matches!(reference, Some(score_names::Reference::Expose)) {
            let mut words = line.split_whitespace();
            let package = words.nth(1).unwrap_or_default();
            let already_listed = line.rsplit_once('[').map_or("", |(_, members)| members);
            let items = root
                .packages()
                .projection()
                .packages
                .into_iter()
                .find(|item| item.id == package)
                .into_iter()
                .flat_map(|item| item.components)
                .filter_map(|component| {
                    let name = component.key.rsplit(['.', '/']).next()?;
                    if !name.starts_with(prefix)
                        || already_listed
                            .split(',')
                            .any(|member| member.trim() == name)
                    {
                        return None;
                    }
                    let mut item = Suggestion::named(name, &component.kind, component.summary);
                    item.detail = component.applicability;
                    Some(item)
                })
                .collect();
            return Response::Completions { items };
        }
        // Read intact draft declarations even with several unrelated errors.
        let program = completion_program(source);
        let program = program
            .as_ref()
            .or_else(|| self.prepared.as_ref().map(|score| &score.program));
        if let Some(reference) = reference {
            let mut items = program.map_or_else(Vec::new, |program| {
                score_names::suggestions(program, reference, prefix)
            });
            items.append(&mut syntax_items);
            return Response::Completions { items };
        }
        let components = contextual_completion_response(
            root.packages(),
            program,
            &SourceCompletionContext::default(),
        )
        .items;
        let mut argument_items = Vec::new();
        let mut hint = None;
        if let Some(call) = call
            && let Some(arguments) = effects::suggestions(&call, prefix)
                .or_else(|| arguments::suggestions(&call, program, &components, cursor, prefix))
        {
            let Some(fallback) = arguments.fallback else {
                return Response::ArgumentCompletions {
                    items: arguments.items,
                    hint: arguments.hint,
                };
            };
            context = fallback;
            hint = Some(arguments.hint);
            argument_items = arguments.items;
        }
        let mut local_items: Vec<_> = program
            .into_iter()
            .flat_map(|program| &program.statements)
            .filter_map(|statement| match (context, statement) {
                (CompletionKind::Bus, Stmt::BusDecl { name, .. }) => {
                    Some((name, "Bus", "Send this voice's events to the named bus."))
                }
                (CompletionKind::Bus, Stmt::InstrumentDecl { name, .. }) => Some((
                    name,
                    "Instrument",
                    "Play this voice through the declared instrument.",
                )),
                (
                    CompletionKind::Expression,
                    Stmt::LetDecl { name, .. } | Stmt::ValueDecl { name, .. },
                ) => Some((
                    name,
                    "Score binding",
                    "Use the value defined in this score.",
                )),
                (
                    CompletionKind::Expression | CompletionKind::Transform,
                    Stmt::TransformDecl { name, .. },
                ) => Some((
                    name,
                    "Score transform",
                    "Apply the named musical transform defined in this score.",
                )),
                _ => None,
            })
            .filter(|(name, _, _)| name.starts_with(prefix))
            .take(12)
            .map(|(name, kind, summary)| Suggestion::named(name, kind, summary))
            .collect();
        if matches!(context, CompletionKind::Expression)
            && let Some(program) = program
        {
            let mut parameters = score_names::parameters(program, cursor, prefix, |_| true);
            parameters.append(&mut local_items);
            local_items = parameters;
        }
        if matches!(context, CompletionKind::Bus) {
            return Response::Completions { items: local_items };
        }
        if matches!(context, CompletionKind::Expression) {
            let top_level = !line.starts_with(char::is_whitespace)
                && line
                    .strip_suffix('=')
                    .or_else(|| line.trim_end().strip_suffix('='))
                    .is_some_and(|binding| {
                        let name = binding
                            .trim()
                            .strip_prefix("let ")
                            .unwrap_or(binding.trim());
                        !name.is_empty()
                            && name
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                    });
            local_items.extend(operations::expression_operations(prefix, top_level));
        }
        if matches!(context, CompletionKind::Transform) {
            local_items.extend(
                root.transform_registry()
                    .registered_names()
                    .filter_map(|name| {
                        let name = name.as_str();
                        if !name.starts_with(prefix) {
                            return None;
                        }
                        operations::transform_explanation(name)
                            .map(|summary| Suggestion::call(name, "Pattern transform", summary))
                    }),
            );
        }
        let imports = program
            .into_iter()
            .flat_map(|program| &program.statements)
            .filter_map(|statement| {
                let Stmt::UseDecl(import) = statement else {
                    return None;
                };
                Some((import.package.join("."), import))
            })
            .collect::<BTreeMap<_, _>>();
        let components = components
            .into_iter()
            .filter(|component| {
                !matches!(context, CompletionKind::Transform) || component.kind == "transform"
            })
            .filter_map(|component| {
                let name = component.key.rsplit('.').next()?;
                let (insert, import) = match imports.get(&component.package) {
                    Some(import) if import.exposing.iter().any(|exposed| exposed == name) => {
                        (name.to_owned(), None)
                    }
                    Some(import) => {
                        let qualifier = if import.alias.is_empty() {
                            import.package.last()?.as_str()
                        } else {
                            import.alias.as_str()
                        };
                        (format!("{qualifier}.{name}"), None)
                    }
                    None => (
                        name.to_owned(),
                        Some(format!("use {} exposing [{name}]", component.package)),
                    ),
                };
                if !insert.starts_with(prefix)
                    && (prefix.contains('.') || !name.starts_with(prefix))
                {
                    return None;
                }
                let detail = match component.applicability {
                    ApplicabilityRecord::Applicable => component.applicability_explanation,
                    ApplicabilityRecord::RequiresBridge { from, to } => {
                        format!("Bridge {from} to {to}. {}", component.remediation)
                    }
                };
                Some(Suggestion {
                    insert,
                    name: None,
                    caret_back: None,
                    import,
                    kind: component.kind,
                    summary: component.summary,
                    detail,
                })
            });
        local_items.extend(components);
        local_items.append(&mut syntax_items);
        if let Some(hint) = hint {
            argument_items.extend(local_items);
            Response::ArgumentCompletions {
                items: argument_items,
                hint,
            }
        } else {
            Response::Completions { items: local_items }
        }
    }
}
