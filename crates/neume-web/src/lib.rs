//! Shared Neume score compilation and bounded audio previews for the browser.

mod preview;

use std::collections::BTreeMap;

use neume_app::completion::{
    ApplicabilityRecord, SourceCompletionContext, contextual_completion_response,
};
use neume_app::document::{CompiledRevision, MAX_SOURCE_BYTES};
use neume_app::source_document::{
    ApplicationDocument, ApplicationDocumentSnapshot, DocumentCommand,
};
use neume_core::{Event, Ticks};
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
    },
    Sounding {
        revision: u64,
    },
    Complete {
        prefix: String,
        source: String,
        cursor: usize,
        context: CompletionKind,
    },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CompletionKind {
    Expression,
    Transform,
    Package,
    Preset,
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
    },
    Sounding,
    Completions {
        items: Vec<Suggestion>,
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
    import: Option<String>,
    kind: String,
    summary: String,
    detail: String,
}

impl Suggestion {
    fn named(insert: &str, kind: &str, summary: impl Into<String>) -> Self {
        Self {
            insert: insert.into(),
            import: None,
            kind: kind.into(),
            summary: summary.into(),
            detail: String::new(),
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

    /// Read the interleaved stereo samples from the last accepted render.
    pub fn audio(&self) -> &[f32] {
        &self.audio
    }

    fn handle(&mut self, command: Request) -> Response {
        match command {
            Request::Compile { command } => self.compile(command),
            Request::Render { sample_rate } => self.render(sample_rate),
            Request::Sounding { revision } => self.sounding(revision),
            Request::Complete {
                prefix,
                source,
                cursor,
                context,
            } => self.complete(&prefix, &source, cursor, context),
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

    fn render(&mut self, sample_rate: u32) -> Response {
        let Some(prepared) = &self.prepared else {
            return Response::error("Check a score before pressing Play.");
        };
        match preview::render(&prepared.program, &prepared.schedule, sample_rate) {
            Ok(audio) => {
                self.audio = audio;
                Response::Rendered {
                    revision: prepared.revision.document().get(),
                    sample_rate,
                    frames: self.audio.len() / 2,
                }
            }
            Err(error) => Response::error(error),
        }
    }

    fn sounding(&mut self, revision: u64) -> Response {
        let Some(prepared) = self
            .prepared
            .as_ref()
            .filter(|score| score.revision.document().get() == revision)
        else {
            return Response::error("That source revision is no longer ready to start.");
        };
        match self.document.mark_sounding(prepared.revision, revision) {
            Ok(()) => Response::Sounding,
            Err(error) => Response::error(error.to_string()),
        }
    }

    fn complete(
        &self,
        prefix: &str,
        source: &str,
        cursor: usize,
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
                    .take(12)
                    .map(|name| {
                        Suggestion::named(name, "Synth preset", preview::preset_summary(name))
                    })
                    .collect(),
            ),
            CompletionKind::Tuning => Some(
                neume_synth::BUILTIN_TUNING_NAMES
                    .iter()
                    .filter(|name| name.starts_with(prefix))
                    .take(12)
                    .map(|name| {
                        Suggestion::named(
                            name,
                            "Tuning",
                            format!("Use the built-in {name} pitch table for this score."),
                        )
                    })
                    .collect(),
            ),
            _ => None,
        };
        if let Some(items) = names {
            return Response::Completions { items };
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
        // A half-typed expression need not hide package imports on other lines.
        let program = parse(source).ok().or_else(|| {
            let line_start = source[..cursor].rfind('\n').map_or(0, |start| start + 1);
            let line_end = source[cursor..]
                .find('\n')
                .map_or(source.len(), |end| cursor + end);
            let mut remaining = source.to_owned();
            remaining.replace_range(line_start..line_end, "");
            parse(&remaining).ok()
        });
        let program = program
            .as_ref()
            .or_else(|| self.prepared.as_ref().map(|score| &score.program));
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
        if matches!(context, CompletionKind::Bus) {
            return Response::Completions { items: local_items };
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
        let components = contextual_completion_response(
            root.packages(),
            program,
            &SourceCompletionContext::default(),
        )
        .items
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
            if !insert.starts_with(prefix) && (prefix.contains('.') || !name.starts_with(prefix)) {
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
                import,
                kind: component.kind,
                summary: component.summary,
                detail,
            })
        });
        local_items.extend(components.take(12usize.saturating_sub(local_items.len())));
        Response::Completions { items: local_items }
    }
}
