//! Shared Neume score compilation and bounded audio previews for the browser.

mod preview;

use neume_app::completion::{
    CompletionRecord, SourceCompletionContext, contextual_completion_response,
};
use neume_app::document::{CompiledRevision, MAX_SOURCE_BYTES};
use neume_app::source_document::{
    ApplicationDocument, ApplicationDocumentSnapshot, DocumentCommand,
};
use neume_dsl::{Program, Schedule, diagnostic::Diagnostic, parse};
use serde::{Deserialize, Serialize};

#[cfg(target_family = "wasm")]
mod wasm;

const MAX_REQUEST_BYTES: usize = 6 * MAX_SOURCE_BYTES + 4096;

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Compile { command: DocumentCommand },
    Render { sample_rate: u32 },
    Sounding { revision: u64 },
    Complete { prefix: String },
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Response {
    Compiled {
        document: ApplicationDocumentSnapshot,
        voices: usize,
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
        items: Vec<CompletionRecord>,
    },
    Error {
        message: String,
    },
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
            Request::Complete { prefix } => self.complete(&prefix),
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

    fn complete(&self, prefix: &str) -> Response {
        let root = match neume_standard::standard() {
            Ok(root) => root,
            Err(error) => return Response::error(error.to_string()),
        };
        let program = self.prepared.as_ref().map(|score| &score.program);
        let items = contextual_completion_response(
            root.packages(),
            program,
            &SourceCompletionContext::default(),
        )
        .items
        .into_iter()
        .filter(|item| {
            item.key
                .rsplit('.')
                .next()
                .is_some_and(|name| name.starts_with(prefix))
        })
        .take(32)
        .collect();
        Response::Completions { items }
    }
}
