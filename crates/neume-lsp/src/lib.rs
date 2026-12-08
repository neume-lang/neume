//! Compiler-backed Language Server Protocol support for Neume.
//!
//! The server deliberately contains no musical package catalog. It reads
//! package contracts from the immutable application registry and delegates
//! syntax, elaboration, formatting, and stable identity production to the
//! existing compiler crates.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufReader, Read, Write};

use neume_dsl::{CompileDiagnostic, CompileLint, ExpandedProgram, Program, Span, Stmt};
use neume_package::{
    CompletionApplicability, CompletionQuery, PackageId, ParameterValueKind, RegistrySnapshot,
    StableKey, completion_items,
};
use serde_json::{Value, json};
use tree_sitter::{Node, Parser, Tree};

mod workspace;

use workspace::WorkspaceIndex;

const TOKEN_TYPES: [&str; 8] = [
    "namespace",
    "type",
    "function",
    "variable",
    "parameter",
    "string",
    "number",
    "enumMember",
];

const DECLARATION_KINDS: &[&str] = &[
    "album_decl",
    "bus_decl",
    "constraint_decl",
    "cue_decl",
    "device_decl",
    "group_decl",
    "hook_decl",
    "input_decl",
    "instrument_decl",
    "let_decl",
    "macro_decl",
    "markov_decl",
    "mod_decl",
    "module_decl",
    "module_signature",
    "module_application",
    "record_decl",
    "scene_decl",
    "solver_decl",
    "surface_decl",
    "transform_decl",
    "value_decl",
    "voice_decl",
];

/// Run one Neume language server session over standard input and output.
///
/// # Errors
///
/// Returns an I/O error if protocol framing fails or the output stream closes.
pub fn run_stdio() -> io::Result<()> {
    let composition = neume_standard::standard().map_err(|error| {
        io::Error::other(format!("package registry initialization failed: {error}"))
    })?;
    let mut server = Server::with_runtime_providers(
        composition.packages().clone(),
        composition.runtime_providers().clone(),
    );
    let stdin = io::stdin();
    let stdout = io::stdout();
    serve(&mut server, stdin.lock(), stdout.lock())
}

fn serve(server: &mut Server, input: impl Read, mut output: impl Write) -> io::Result<()> {
    let mut input = BufReader::new(input);
    loop {
        let Some(message) =
            neume_jsonrpc::read_message(&mut input, neume_jsonrpc::DEFAULT_MAX_MESSAGE_BYTES)?
        else {
            return Ok(());
        };
        let outcome = server.handle(&message);
        for notification in outcome.notifications {
            neume_jsonrpc::write_message(&mut output, &notification)?;
        }
        if let Some(response) = outcome.response {
            neume_jsonrpc::write_message(&mut output, &response)?;
        }
        if outcome.exit {
            return Ok(());
        }
    }
}

#[derive(Default)]
struct Outcome {
    response: Option<Value>,
    notifications: Vec<Value>,
    exit: bool,
}

struct Server {
    registry: RegistrySnapshot,
    providers: neume_dsl::RuntimeProviders,
    documents: BTreeMap<String, Document>,
    workspace: Option<WorkspaceIndex>,
    shutdown_requested: bool,
}

impl Server {
    #[cfg(test)]
    fn new(registry: RegistrySnapshot) -> Self {
        Self::with_runtime_providers(registry, neume_dsl::RuntimeProviders::new())
    }

    fn with_runtime_providers(
        registry: RegistrySnapshot,
        providers: neume_dsl::RuntimeProviders,
    ) -> Self {
        Self {
            registry,
            providers,
            documents: BTreeMap::new(),
            workspace: None,
            shutdown_requested: false,
        }
    }

    fn handle(&mut self, message: &Value) -> Outcome {
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);

        let mut notifications = Vec::new();
        let result = match method {
            Some("initialize") => Ok(initialize_result()),
            Some("initialized") | Some("$/setTrace") | Some("$/cancelRequest") => {
                return Outcome::default();
            }
            Some("shutdown") => {
                self.shutdown_requested = true;
                Ok(Value::Null)
            }
            Some("exit") => {
                return Outcome {
                    exit: true,
                    ..Outcome::default()
                };
            }
            Some("textDocument/didOpen") => {
                if let Some((uri, version, text)) = open_params(&params) {
                    let document = Document::with_runtime_providers(
                        uri.clone(),
                        version,
                        text,
                        &self.registry,
                        &self.providers,
                    );
                    notifications.push(publish_diagnostics(&uri, &document));
                    self.documents.insert(uri, document);
                }
                return Outcome {
                    notifications,
                    ..Outcome::default()
                };
            }
            Some("textDocument/didChange") => {
                if let Some((uri, version, text)) = change_params(&params) {
                    let document = Document::with_runtime_providers(
                        uri.clone(),
                        version,
                        text,
                        &self.registry,
                        &self.providers,
                    );
                    notifications.push(publish_diagnostics(&uri, &document));
                    self.documents.insert(uri, document);
                }
                return Outcome {
                    notifications,
                    ..Outcome::default()
                };
            }
            Some("textDocument/didClose") => {
                if let Some(uri) = text_document_uri(&params) {
                    self.documents.remove(uri);
                    notifications.push(json!({
                        "jsonrpc": "2.0",
                        "method": "textDocument/publishDiagnostics",
                        "params": {"uri": uri, "diagnostics": []}
                    }));
                }
                return Outcome {
                    notifications,
                    ..Outcome::default()
                };
            }
            Some("textDocument/hover") => self.with_document(&params, |document, position| {
                Ok(document.hover(position, &self.registry))
            }),
            Some("textDocument/codeAction") => {
                let Some(uri) = text_document_uri(&params) else {
                    return error_outcome(id, -32602, "code actions require textDocument.uri");
                };
                let range = params.get("range");
                let start =
                    position_param(&json!({"position": range.and_then(|r| r.get("start"))}));
                let end = position_param(&json!({"position": range.and_then(|r| r.get("end"))}));
                start.and_then(|start| {
                    end.map(|end| {
                        self.documents
                            .get(uri)
                            .map_or_else(|| json!([]), |document| document.hole_actions(start, end))
                    })
                })
            }
            Some("textDocument/completion") => self.with_document(&params, |document, _| {
                Ok(document.completions(&self.registry, self.workspace.as_ref()))
            }),
            Some("textDocument/definition") => self.with_document(&params, |document, position| {
                Ok(document.definition(position, self.workspace.as_ref()))
            }),
            Some("textDocument/references") => self.with_document(&params, |document, position| {
                let include_declaration = params
                    .pointer("/context/includeDeclaration")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                Ok(document.references(position, include_declaration))
            }),
            Some("textDocument/rename") => self.with_document(&params, |document, position| {
                let new_name = params
                    .get("newName")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid_params("rename requires newName"))?;
                if !valid_identifier(new_name) {
                    return Err(invalid_params("newName is not a Neume identifier"));
                }
                Ok(document.rename(position, new_name))
            }),
            Some("textDocument/formatting") => {
                let Some(uri) = text_document_uri(&params) else {
                    return error_outcome(id, -32602, "formatting requires textDocument.uri");
                };
                Ok(self
                    .documents
                    .get(uri)
                    .map_or_else(|| Value::Array(Vec::new()), Document::formatting))
            }
            Some("textDocument/semanticTokens/full") => {
                let Some(uri) = text_document_uri(&params) else {
                    return error_outcome(id, -32602, "semantic tokens require textDocument.uri");
                };
                Ok(self
                    .documents
                    .get(uri)
                    .map_or_else(|| json!({"data": []}), Document::semantic_tokens))
            }
            Some("neume/packageHelp") => Ok(self.package_help(&params)),
            Some("neume/projectMetadata") => self.project_metadata(&params),
            Some(other) => Err(rpc_error(-32601, format!("method not found: {other}"))),
            None => Err(rpc_error(-32600, "request has no method")),
        };

        let response = id.map(|id| match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
        });
        Outcome {
            response,
            notifications,
            exit: false,
        }
    }

    fn with_document(
        &self,
        params: &Value,
        operation: impl FnOnce(&Document, Position) -> Result<Value, Value>,
    ) -> Result<Value, Value> {
        let uri = text_document_uri(params)
            .ok_or_else(|| invalid_params("request requires textDocument.uri"))?;
        let position = position_param(params)?;
        let document = self
            .documents
            .get(uri)
            .ok_or_else(|| invalid_params("document is not open"))?;
        operation(document, position)
    }

    fn package_help(&self, params: &Value) -> Value {
        let requested = params
            .get("component")
            .or_else(|| params.get("package"))
            .and_then(Value::as_str);
        let packages = self
            .registry
            .packages()
            .filter(|contract| {
                requested.is_none_or(|needle| {
                    contract.id.as_str() == needle
                        || contract
                            .components()
                            .any(|component| component.key.as_str() == needle)
                })
            })
            .map(package_contract_json)
            .collect::<Vec<_>>();
        json!({
            "registry": self.registry.id().as_str(),
            "revision": self.registry.revision(),
            "packages": packages
        })
    }

    fn project_metadata(&mut self, params: &Value) -> Result<Value, Value> {
        let specification = params
            .get("specification")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid_params("project metadata requires specification"))?;
        let lock = params.get("lock").and_then(Value::as_str);
        let metadata = neume_project::inspect_project(
            std::path::Path::new(specification),
            lock.map(std::path::Path::new),
        )
        .map_err(|error| rpc_error(-32020, error.to_string()))?;
        let next_workspace = if metadata.lock.is_some() {
            Some(
                WorkspaceIndex::from_verified_project(
                    std::path::Path::new(specification),
                    &metadata,
                )
                .map_err(|error| rpc_error(-32021, error.to_string()))?,
            )
        } else {
            None
        };
        let mut result = serde_json::to_value(metadata)
            .map_err(|error| rpc_error(-32603, format!("could not serialize metadata: {error}")))?;
        if let Some(index) = &next_workspace {
            result["workspace_index"] = index.projection().clone();
            self.workspace = next_workspace;
        } else {
            result["workspace_index"] = json!({
                "status": "not_indexed",
                "reason": "a verified lock is required"
            });
            self.workspace = None;
        }
        Ok(result)
    }
}

fn initialize_result() -> Value {
    json!({
        "capabilities": {
            "textDocumentSync": {
                "openClose": true,
                "change": 1,
                "save": {"includeText": false}
            },
            "hoverProvider": true,
            "codeActionProvider": {"codeActionKinds": ["quickfix"]},
            "completionProvider": {
                "resolveProvider": false,
                "triggerCharacters": [".", ":", "@", "|"]
            },
            "definitionProvider": true,
            "referencesProvider": true,
            "renameProvider": {"prepareProvider": false},
            "documentFormattingProvider": true,
            "semanticTokensProvider": {
                "legend": {
                    "tokenTypes": TOKEN_TYPES,
                    "tokenModifiers": ["declaration", "readonly"]
                },
                "full": true
            },
            "experimental": {
                "neumePackageHelp": true,
                "neumeProjectMetadata": true,
                "neumeProjectIndex": true,
                "stableSourceIdentities": true
            }
        },
        "serverInfo": {"name": "neume-lsp", "version": env!("CARGO_PKG_VERSION")}
    })
}

fn package_contract_json(contract: &neume_package::PackageContract) -> Value {
    json!({
        "id": contract.id.as_str(),
        "version": contract.version.to_string(),
        "summary": contract.summary,
        "documentation": {
            "overview": contract.documentation.overview,
            "tutorials": contract.documentation.tutorials,
            "reference": contract.documentation.reference
        },
        "components": contract.components().map(|component| json!({
            "key": component.key.as_str(),
            "kind": component.kind.as_str(),
            "inputSort": component.input_sort.as_ref().map(StableKey::as_str),
            "outputSort": component.output_sort.as_ref().map(StableKey::as_str),
            "summary": component.summary,
            "applicability": component.applicability,
            "remediation": component.remediation,
            "requires": component.requires.iter().map(StableKey::as_str).collect::<Vec<_>>(),
            "provides": component.provides.iter().map(StableKey::as_str).collect::<Vec<_>>()
        })).collect::<Vec<_>>(),
        "sources": contract.provenance.sources.iter().map(|source| json!({
            "key": source.key.as_str(),
            "citation": source.citation,
            "locator": source.locator
        })).collect::<Vec<_>>(),
        "modelingLimits": contract.modeling_limits.iter().map(|limit| json!({
            "key": limit.key.as_str(),
            "description": limit.description
        })).collect::<Vec<_>>()
    })
}

struct Document {
    version: i64,
    source: String,
    program: Option<Program>,
    expanded: Option<ExpandedProgram>,
    diagnostics: Vec<Value>,
    syntax: SyntaxIndex,
}

impl Document {
    #[cfg(test)]
    fn new(uri: String, version: i64, source: String, registry: &RegistrySnapshot) -> Self {
        Self::with_runtime_providers(
            uri,
            version,
            source,
            registry,
            &neume_dsl::RuntimeProviders::new(),
        )
    }

    fn with_runtime_providers(
        uri: String,
        version: i64,
        source: String,
        registry: &RegistrySnapshot,
        providers: &neume_dsl::RuntimeProviders,
    ) -> Self {
        let (program, expanded, diagnostics) = analyze(&source, registry, providers);
        let syntax = SyntaxIndex::new(uri, &source);
        Self {
            version,
            source,
            program,
            expanded,
            diagnostics,
            syntax,
        }
    }

    fn hover(&self, position: Position, registry: &RegistrySnapshot) -> Value {
        let Some(byte) = position_to_byte(&self.source, position) else {
            return Value::Null;
        };
        if let Some(goal) = self
            .expanded
            .iter()
            .flat_map(|program| &program.holes)
            .find(|goal| (goal.span.start as usize..goal.span.end as usize).contains(&byte))
        {
            return json!({
                "contents": {"kind": "plaintext", "value": goal.to_string()},
                "range": lsp_range(&self.source, goal.span),
            });
        }
        let Some(word) = self.syntax.word_at(byte) else {
            return Value::Null;
        };
        let qualified = self.syntax.qualified_word(word, &self.source);

        if let Some((name, expression)) = self.expanded.as_ref().and_then(|expanded| {
            expanded
                .definitions
                .iter()
                .find(|(name, _)| name == qualified.unwrap_or(&word.text))
        }) {
            return json!({
                "contents": {
                    "kind": "markdown",
                    "value": format!(
                        "```neume\n{} : {}\n```\n\nStable core identity: `{}`",
                        name, expression.ty, expression.id
                    )
                },
                "range": lsp_range(&self.source, word.span)
            });
        }

        if let Some(item) = component_for_word(registry, self.program.as_ref(), &word.text) {
            let parameters = item
                .parameters
                .iter()
                .map(|parameter| {
                    format!(
                        "- `{}`: {}{}",
                        parameter.key,
                        parameter_kind(&parameter.value_kind),
                        if parameter.required {
                            " (required)"
                        } else {
                            ""
                        }
                    )
                })
                .collect::<Vec<_>>();
            let parameter_text = if parameters.is_empty() {
                String::new()
            } else {
                format!("\n\nParameters\n\n{}", parameters.join("\n"))
            };
            return json!({
                "contents": {
                    "kind": "markdown",
                    "value": format!(
                        "**{}** from `{}`\n\n{}\n\nApplies to: {}\n\nHelp: {}{}",
                        item.key,
                        item.package,
                        item.summary,
                        item.applicability_explanation,
                        item.remediation,
                        parameter_text
                    )
                },
                "range": lsp_range(&self.source, word.span)
            });
        }
        Value::Null
    }

    fn hole_actions(&self, start: Position, end: Position) -> Value {
        let Some((start, end)) =
            position_to_byte(&self.source, start).zip(position_to_byte(&self.source, end))
        else {
            return json!([]);
        };
        let fixes = self
            .expanded
            .iter()
            .flat_map(|program| &program.holes)
            .filter(|goal| (goal.span.start as usize) <= end && start < goal.span.end as usize)
            .flat_map(|goal| {
                goal.bindings.iter().filter(|(name, ty)| {
                    *ty == &goal.expected && name.split('.').all(valid_identifier)
                }).take(12).map(|(name, _)| json!({
                    "title": format!("Fill ?{} with {name}", goal.name),
                    "kind": "quickfix",
                    "edit": {"documentChanges": [{
                        "textDocument": {"uri": self.syntax.uri, "version": self.version},
                        "edits": [{"range": lsp_range(&self.source, goal.span), "newText": name}],
                    }]},
                }))
            })
            .collect::<Vec<_>>();
        json!(fixes)
    }

    fn completions(
        &self,
        registry: &RegistrySnapshot,
        workspace: Option<&WorkspaceIndex>,
    ) -> Value {
        let imported_items = match (workspace, self.program.as_ref()) {
            (Some(workspace), Some(program)) => workspace
                .imported_definitions(&self.syntax.uri, program)
                .into_iter()
                .map(|definition| {
                    json!({
                        "label": definition.word.text,
                        "kind": symbol_completion_kind(&definition.word.kind),
                        "detail": format!("imported {} from module root {}", definition.word.kind, definition.root_id),
                        "sortText": format!("1:{}:{}", definition.root_id, definition.word.text),
                        "data": {
                            "uri": definition.uri,
                            "moduleRoot": definition.root_id,
                            "sourceSpan": [definition.word.span.start, definition.word.span.end]
                        }
                    })
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let extension_items =
            workspace.map_or_else(Vec::new, WorkspaceIndex::extension_completion_items);
        let query = completion_query(registry, self.program.as_ref());
        let aliases = package_aliases(self.program.as_ref());
        let items = completion_items(registry, &query)
            .into_iter()
            .map(|item| {
                let leaf = stable_leaf(item.key.as_str());
                let package = item.package.as_str();
                let insert = aliases
                    .get(package)
                    .map_or_else(|| leaf.to_owned(), |alias| {
                        if alias.exposing.contains(leaf) {
                            leaf.to_owned()
                        } else {
                            format!("{}.{}", alias.name, leaf)
                        }
                    });
                let parameters = item
                    .parameters
                    .iter()
                    .enumerate()
                    .map(|(index, parameter)| {
                        format!("{}: ${{{}:{}}}", parameter.key, index + 1, parameter.key)
                    })
                    .collect::<Vec<_>>();
                let insert_text = if parameters.is_empty() {
                    format!("{insert}()")
                } else {
                    format!("{insert}({})", parameters.join(", "))
                };
                let applicability = match item.applicability {
                    CompletionApplicability::Applicable => "applicable".to_owned(),
                    CompletionApplicability::RequiresBridge { from, to } => {
                        format!("requires bridge from {from} to {to}")
                    }
                };
                json!({
                    "label": insert,
                    "kind": completion_kind(item.kind.as_str()),
                    "detail": format!("{} | {} | {}", item.package, item.kind.as_str(), applicability),
                    "documentation": {
                        "kind": "markdown",
                        "value": format!(
                            "{}\n\nApplies to: {}\n\nHelp: {}",
                            item.summary, item.applicability_explanation, item.remediation
                        )
                    },
                    "insertText": insert_text,
                    "insertTextFormat": 2,
                    "sortText": format!("0:{}:{}", item.package, item.key),
                    "filterText": format!("{} {}", leaf, item.key),
                    "data": {
                        "package": item.package.as_str(),
                        "component": item.key.as_str(),
                        "registryRevision": registry.revision()
                    }
                })
            })
            .chain(self.syntax.definitions.iter().map(|definition| {
                json!({
                    "label": definition.text,
                    "kind": symbol_completion_kind(&definition.kind),
                    "detail": format!("local {}", definition.kind),
                    "sortText": format!("1:{}", definition.text),
                    "data": {"sourceSpan": [definition.span.start, definition.span.end]}
                })
            }))
            .chain(imported_items)
            .chain(extension_items)
            .collect::<Vec<_>>();
        json!({"isIncomplete": false, "items": items})
    }

    fn definition(&self, position: Position, workspace: Option<&WorkspaceIndex>) -> Value {
        let Some(byte) = position_to_byte(&self.source, position) else {
            return Value::Null;
        };
        let Some(word) = self.syntax.word_at(byte) else {
            return Value::Null;
        };
        if self.is_typed_member(word) {
            let Some(name) = self.syntax.qualified_word(word, &self.source) else {
                return Value::Null;
            };
            let declaration = self
                .expanded
                .iter()
                .flat_map(|program| &program.definitions)
                .find(|(key, _)| key == name)
                .and_then(|(_, member)| {
                    self.syntax.definitions.iter().find(|definition| {
                        definition.text == word.text
                            && member.span.start <= definition.span.start
                            && definition.span.end <= member.span.end
                    })
                });
            return declaration.map_or(Value::Null, |definition| {
                json!({
                    "uri": self.syntax.uri,
                    "range": lsp_range(&self.source, definition.span)
                })
            });
        }
        if let Some(definition) = self
            .syntax
            .definitions
            .iter()
            .find(|definition| definition.text == word.text)
        {
            return json!({
                "uri": self.syntax.uri,
                "range": lsp_range(&self.source, definition.span)
            });
        }
        let Some(program) = self.program.as_ref() else {
            return Value::Null;
        };
        workspace
            .into_iter()
            .flat_map(|workspace| workspace.imported_definitions(&self.syntax.uri, program))
            .find(|definition| definition.word.text == word.text)
            .map_or(Value::Null, |definition| {
                json!({
                    "uri": definition.uri,
                    "range": lsp_range(definition.source, definition.word.span)
                })
            })
    }

    fn references(&self, position: Position, include_declaration: bool) -> Value {
        let Some(byte) = position_to_byte(&self.source, position) else {
            return Value::Array(Vec::new());
        };
        let Some(word) = self.syntax.word_at(byte) else {
            return Value::Array(Vec::new());
        };
        if self.is_typed_member(word) {
            return Value::Array(Vec::new());
        }
        let definition_spans = self
            .syntax
            .definitions
            .iter()
            .filter(|definition| definition.text == word.text)
            .map(|definition| (definition.span.start, definition.span.end))
            .collect::<BTreeSet<_>>();
        Value::Array(
            self.syntax
                .words
                .iter()
                .filter(|candidate| candidate.text == word.text)
                .filter(|candidate| {
                    include_declaration
                        || !definition_spans.contains(&(candidate.span.start, candidate.span.end))
                })
                .map(|candidate| {
                    json!({
                        "uri": self.syntax.uri,
                        "range": lsp_range(&self.source, candidate.span)
                    })
                })
                .collect(),
        )
    }

    fn rename(&self, position: Position, new_name: &str) -> Value {
        let Some(byte) = position_to_byte(&self.source, position) else {
            return Value::Null;
        };
        let Some(word) = self.syntax.word_at(byte) else {
            return Value::Null;
        };
        if self.is_typed_member(word)
            || !self
                .syntax
                .definitions
                .iter()
                .any(|definition| definition.text == word.text)
        {
            return Value::Null;
        }
        let edits = self
            .syntax
            .words
            .iter()
            .filter(|candidate| candidate.text == word.text)
            .map(|candidate| {
                json!({
                    "range": lsp_range(&self.source, candidate.span),
                    "newText": new_name
                })
            })
            .collect::<Vec<_>>();
        json!({"changes": {self.syntax.uri.clone(): edits}})
    }

    fn is_typed_member(&self, word: &Word) -> bool {
        self.program
            .iter()
            .flat_map(|program| &program.statements)
            .any(|stmt| match stmt {
                Stmt::ModuleSignatureDecl { members, .. } => {
                    members.iter().any(|member| member.name == word.text)
                }
                Stmt::ModuleDecl {
                    signature: Some(_),
                    body,
                    ..
                } => body
                    .iter()
                    .any(|stmt| matches!(stmt, Stmt::ValueDecl { name, .. } if *name == word.text)),
                _ => false,
            })
    }

    fn formatting(&self) -> Value {
        let Some(program) = &self.program else {
            return Value::Array(Vec::new());
        };
        let mut formatted = neume_dsl::unparse(program);
        if !formatted.ends_with('\n') {
            formatted.push('\n');
        }
        if formatted == self.source {
            return Value::Array(Vec::new());
        }
        json!([{
            "range": {
                "start": {"line": 0, "character": 0},
                "end": byte_to_position(&self.source, self.source.len())
            },
            "newText": formatted
        }])
    }

    fn semantic_tokens(&self) -> Value {
        let mut tokens = self.syntax.semantic_tokens.clone();
        tokens.sort_by_key(|token| (token.start.line, token.start.character));
        let mut previous = Position {
            line: 0,
            character: 0,
        };
        let mut data = Vec::with_capacity(tokens.len() * 5);
        for token in tokens {
            let delta_line = token.start.line - previous.line;
            let delta_start = if delta_line == 0 {
                token.start.character - previous.character
            } else {
                token.start.character
            };
            data.extend([
                delta_line,
                delta_start,
                token.length,
                token.token_type,
                token.modifiers,
            ]);
            previous = token.start;
        }
        json!({"data": data})
    }
}

fn analyze(
    source: &str,
    registry: &RegistrySnapshot,
    providers: &neume_dsl::RuntimeProviders,
) -> (Option<Program>, Option<ExpandedProgram>, Vec<Value>) {
    match neume_dsl::parse(source) {
        Ok(program) => match neume_dsl::Compiler::new(registry)
            .with_runtime_providers(providers)
            .elaborate(&program)
        {
            Ok(expanded) => {
                let diagnostics = expanded
                    .lints
                    .iter()
                    .map(|lint| lint_diagnostic(source, lint))
                    .chain(expanded.holes.iter().map(|goal| {
                        json!({
                            "range": lsp_range(source, goal.span),
                            "severity": 3,
                            "code": "dsl.hole-goal",
                            "source": "neume",
                            "message": goal.to_string(),
                            "data": {"expected": goal.expected, "bindings": goal.bindings},
                        })
                    }))
                    .collect();
                (Some(program), Some(expanded), diagnostics)
            }
            Err(diagnostics) => {
                let rendered = diagnostics
                    .iter()
                    .map(|diagnostic| compile_diagnostic(source, diagnostic))
                    .collect();
                (Some(program), None, rendered)
            }
        },
        Err(error) => {
            let diagnostic =
                neume_dsl::diagnostic::Diagnostic::from_walk_error(&error, source, "memory.neu");
            let message = diagnostic_message(
                &diagnostic.message,
                diagnostic.hints.iter().map(String::as_str),
            );
            let span = diagnostic
                .byte
                .map_or_else(Span::default, |byte| byte_span(source, byte));
            (
                None,
                None,
                vec![json!({
                    "range": lsp_range(source, span),
                    "severity": 1,
                    "code": diagnostic.code.0,
                    "source": "neume",
                    "message": message,
                    "data": {"hints": diagnostic.hints}
                })],
            )
        }
    }
}

fn compile_diagnostic(source: &str, diagnostic: &CompileDiagnostic) -> Value {
    let message = diagnostic_message(&diagnostic.message, diagnostic.remediation.as_deref());
    json!({
        "range": lsp_range(source, diagnostic.primary),
        "severity": 1,
        "code": diagnostic.code,
        "source": "neume",
        "message": message,
        "data": {
            "applicability": diagnostic.applicability,
            "remediation": diagnostic.remediation,
            "expandedCore": diagnostic.expanded_core
        }
    })
}

fn lint_diagnostic(source: &str, lint: &CompileLint) -> Value {
    let remediation = format!(
        "use package component `{}` from `{}`",
        lint.abstraction.component, lint.abstraction.package
    );
    json!({
        "range": lsp_range(source, lint.span),
        "severity": 2,
        "code": lint.code,
        "source": "neume",
        "message": diagnostic_message(&lint.message, [remediation.as_str()]),
        "data": {
            "package": lint.abstraction.package,
            "component": lint.abstraction.component,
            "stableIdentity": lint.abstraction.to_string()
        }
    })
}

fn diagnostic_message<'a>(message: &str, help: impl IntoIterator<Item = &'a str>) -> String {
    let mut rendered = message.to_owned();
    for item in help {
        if !item.is_empty() {
            rendered.push_str("\nHelp: ");
            rendered.push_str(item);
        }
    }
    rendered
}

fn publish_diagnostics(uri: &str, document: &Document) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "version": document.version,
            "diagnostics": document.diagnostics
        }
    })
}

fn completion_query(registry: &RegistrySnapshot, program: Option<&Program>) -> CompletionQuery {
    let active_packages = program
        .into_iter()
        .flat_map(|program| &program.statements)
        .filter_map(|statement| {
            let Stmt::UseDecl(package_use) = statement else {
                return None;
            };
            PackageId::new(package_use.package.join(".")).ok()
        })
        .collect();
    let projection = registry.projection();
    let mut available_capabilities = BTreeSet::new();
    for package in projection.packages {
        for model in package.models {
            available_capabilities.extend(
                model
                    .capabilities
                    .into_iter()
                    .filter_map(|key| StableKey::new(key).ok()),
            );
        }
        for component in package.components {
            available_capabilities.extend(
                component
                    .provides
                    .into_iter()
                    .filter_map(|key| StableKey::new(key).ok()),
            );
        }
    }
    CompletionQuery {
        active_packages,
        inferred_sort: None,
        available_capabilities,
        include_requires_bridge: true,
    }
}

#[derive(Clone)]
struct PackageAlias {
    name: String,
    exposing: BTreeSet<String>,
}

fn package_aliases(program: Option<&Program>) -> BTreeMap<String, PackageAlias> {
    program
        .into_iter()
        .flat_map(|program| &program.statements)
        .filter_map(|statement| {
            let Stmt::UseDecl(package_use) = statement else {
                return None;
            };
            let package = package_use.package.join(".");
            let fallback = package_use
                .package
                .last()
                .cloned()
                .unwrap_or_else(|| "package".to_owned());
            Some((
                package,
                PackageAlias {
                    name: if package_use.alias.is_empty() {
                        fallback
                    } else {
                        package_use.alias.clone()
                    },
                    exposing: package_use.exposing.iter().cloned().collect(),
                },
            ))
        })
        .collect()
}

fn component_for_word(
    registry: &RegistrySnapshot,
    program: Option<&Program>,
    word: &str,
) -> Option<neume_package::CompletionItem> {
    let query = completion_query(registry, program);
    completion_items(registry, &query)
        .into_iter()
        .find(|item| item.key.as_str() == word || stable_leaf(item.key.as_str()) == word)
}

fn stable_leaf(key: &str) -> &str {
    key.rsplit('.').next().unwrap_or(key)
}

fn parameter_kind(kind: &ParameterValueKind) -> String {
    match kind {
        ParameterValueKind::Boolean => "Boolean".to_owned(),
        ParameterValueKind::Integer => "Integer".to_owned(),
        ParameterValueKind::Text => "Text".to_owned(),
        ParameterValueKind::Sort(sort) => sort.as_str().to_owned(),
    }
}

fn completion_kind(kind: &str) -> u32 {
    match kind {
        "constructor" => 4,
        "transform" | "constraint" | "policy" | "realizer" => 3,
        _ => 9,
    }
}

fn symbol_completion_kind(kind: &str) -> u32 {
    match kind {
        "transform_decl" | "macro_decl" => 3,
        "module_decl" | "module_signature" | "module_application" => 9,
        "record_decl" => 22,
        _ => 6,
    }
}

#[derive(Clone)]
struct Word {
    text: String,
    span: Span,
    kind: String,
}

struct SyntaxIndex {
    uri: String,
    words: Vec<Word>,
    definitions: Vec<Word>,
    semantic_tokens: Vec<SemanticToken>,
    tree: Option<Tree>,
}

impl SyntaxIndex {
    fn new(uri: String, source: &str) -> Self {
        let mut parser = Parser::new();
        let tree = parser
            .set_language(&neume_grammar::LANGUAGE.into())
            .ok()
            .and_then(|()| parser.parse(source, None));
        let mut index = Self {
            uri,
            words: Vec::new(),
            definitions: Vec::new(),
            semantic_tokens: Vec::new(),
            tree,
        };
        if let Some(tree) = &index.tree {
            let root = tree.root_node();
            collect_nodes(
                root,
                source,
                &mut index.words,
                &mut index.definitions,
                &mut index.semantic_tokens,
            );
        }
        index
    }

    fn word_at(&self, byte: usize) -> Option<&Word> {
        self.words.iter().find(|word| {
            usize::try_from(word.span.start).is_ok_and(|start| start <= byte)
                && usize::try_from(word.span.end).is_ok_and(|end| byte <= end)
        })
    }

    fn qualified_word<'a>(&self, word: &Word, source: &'a str) -> Option<&'a str> {
        let root = self.tree.as_ref()?.root_node();
        let end = word.span.end as usize;
        let node = root.descendant_for_byte_range(word.span.start as usize, end)?;
        let parent = node.parent()?;
        if matches!(parent.kind(), "qualified_ident" | "field_expr")
            && parent.start_byte() < node.start_byte()
        {
            source.get(parent.start_byte()..end)
        } else {
            None
        }
    }
}

fn collect_nodes(
    node: Node<'_>,
    source: &str,
    words: &mut Vec<Word>,
    definitions: &mut Vec<Word>,
    semantic_tokens: &mut Vec<SemanticToken>,
) {
    if node.kind() == "identifier" {
        let text = node
            .utf8_text(source.as_bytes())
            .unwrap_or_default()
            .to_owned();
        let span = node_span(node);
        let parent = node.parent();
        let field = parent.and_then(|parent| field_name(parent, node));
        let parent_kind = parent.map_or("", |parent| parent.kind());
        let word = Word {
            text,
            span,
            kind: parent_kind.to_owned(),
        };
        let is_definition = field == Some("name") && DECLARATION_KINDS.contains(&parent_kind);
        if is_definition {
            definitions.push(word.clone());
        }
        semantic_tokens.push(SemanticToken::from_node(
            node,
            source,
            if is_definition {
                semantic_type_for_declaration(parent_kind)
            } else if field == Some("alias") {
                0
            } else if field == Some("sort") || field == Some("annotation") {
                1
            } else if field == Some("params") {
                4
            } else {
                3
            },
            u32::from(is_definition),
        ));
        words.push(word);
    } else if let Some(token_type) = semantic_type_for_node(node.kind()) {
        semantic_tokens.push(SemanticToken::from_node(node, source, token_type, 0));
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_nodes(child, source, words, definitions, semantic_tokens);
    }
}

fn field_name(parent: Node<'_>, child: Node<'_>) -> Option<&'static str> {
    (0..parent.child_count()).find_map(|index| {
        let index = u32::try_from(index).ok()?;
        let candidate = parent.child(index)?;
        if candidate.id() == child.id() {
            parent.field_name_for_child(index)
        } else {
            None
        }
    })
}

fn semantic_type_for_declaration(kind: &str) -> u32 {
    match kind {
        "module_decl" | "module_signature" | "module_application" => 0,
        "record_decl" => 1,
        "constraint_decl" | "macro_decl" | "transform_decl" => 2,
        _ => 3,
    }
}

fn semantic_type_for_node(kind: &str) -> Option<u32> {
    match kind {
        "string" | "mini_string" => Some(5),
        "integer" | "float" | "fraction" => Some(6),
        "symbol" => Some(7),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct SemanticToken {
    start: Position,
    length: u32,
    token_type: u32,
    modifiers: u32,
}

impl SemanticToken {
    fn from_node(node: Node<'_>, source: &str, token_type: u32, modifiers: u32) -> Self {
        let start = position_for_byte(source, node.start_byte());
        let length = if node.start_position().row == node.end_position().row {
            u32::try_from(
                source[node.start_byte()..node.end_byte()]
                    .chars()
                    .map(char::len_utf16)
                    .sum::<usize>(),
            )
            .unwrap_or(u32::MAX)
        } else {
            1
        };
        Self {
            start,
            length,
            token_type,
            modifiers,
        }
    }
}

fn node_span(node: Node<'_>) -> Span {
    Span::new(
        u32::try_from(node.start_byte()).unwrap_or(u32::MAX),
        u32::try_from(node.end_byte()).unwrap_or(u32::MAX),
    )
}

#[derive(Clone, Copy)]
struct Position {
    line: u32,
    character: u32,
}

fn position_param(params: &Value) -> Result<Position, Value> {
    let position = params
        .get("position")
        .ok_or_else(|| invalid_params("request requires position"))?;
    let line = position
        .get("line")
        .and_then(Value::as_u64)
        .and_then(|line| u32::try_from(line).ok())
        .ok_or_else(|| invalid_params("position.line must be a u32"))?;
    let character = position
        .get("character")
        .and_then(Value::as_u64)
        .and_then(|character| u32::try_from(character).ok())
        .ok_or_else(|| invalid_params("position.character must be a u32"))?;
    Ok(Position { line, character })
}

fn position_to_byte(source: &str, position: Position) -> Option<usize> {
    let line = source
        .split_inclusive('\n')
        .nth(usize::try_from(position.line).ok()?)?;
    let line_start = source
        .split_inclusive('\n')
        .take(usize::try_from(position.line).ok()?)
        .map(str::len)
        .sum::<usize>();
    let mut utf16 = 0_u32;
    for (byte, character) in line.char_indices() {
        if utf16 >= position.character {
            return Some(line_start + byte);
        }
        utf16 = utf16.saturating_add(u32::try_from(character.len_utf16()).ok()?);
    }
    (utf16 == position.character).then_some(line_start + line.len())
}

fn byte_to_position(source: &str, byte: usize) -> Value {
    let position = position_for_byte(source, byte);
    json!({
        "line": position.line,
        "character": position.character
    })
}

fn position_for_byte(source: &str, byte: usize) -> Position {
    let byte = byte.min(source.len());
    let prefix = &source[..byte];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count();
    let line_start = prefix.rfind('\n').map_or(0, |index| index + 1);
    let character = prefix[line_start..]
        .chars()
        .map(char::len_utf16)
        .sum::<usize>();
    Position {
        line: u32::try_from(line).unwrap_or(u32::MAX),
        character: u32::try_from(character).unwrap_or(u32::MAX),
    }
}

fn lsp_range(source: &str, span: Span) -> Value {
    let start = usize::try_from(span.start).unwrap_or(source.len());
    let end = usize::try_from(span.end).unwrap_or(source.len());
    json!({
        "start": byte_to_position(source, start),
        "end": byte_to_position(source, end)
    })
}

fn byte_span(source: &str, byte: usize) -> Span {
    let start = byte.min(source.len());
    let end = source[start..]
        .chars()
        .next()
        .map_or(start, |character| start + character.len_utf8());
    Span::new(
        u32::try_from(start).unwrap_or(u32::MAX),
        u32::try_from(end).unwrap_or(u32::MAX),
    )
}

fn valid_identifier(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first == '_' || first.is_alphabetic())
        && characters
            .all(|character| character == '_' || character == '-' || character.is_alphanumeric())
}

fn open_params(params: &Value) -> Option<(String, i64, String)> {
    let document = params.get("textDocument")?;
    Some((
        document.get("uri")?.as_str()?.to_owned(),
        document.get("version").and_then(Value::as_i64).unwrap_or(0),
        document.get("text")?.as_str()?.to_owned(),
    ))
}

fn change_params(params: &Value) -> Option<(String, i64, String)> {
    let document = params.get("textDocument")?;
    let text = params
        .get("contentChanges")?
        .as_array()?
        .last()?
        .get("text")?
        .as_str()?
        .to_owned();
    Some((
        document.get("uri")?.as_str()?.to_owned(),
        document.get("version").and_then(Value::as_i64).unwrap_or(0),
        text,
    ))
}

fn text_document_uri(params: &Value) -> Option<&str> {
    params.get("textDocument")?.get("uri")?.as_str()
}

fn rpc_error(code: i32, message: impl Into<String>) -> Value {
    json!({"code": code, "message": message.into()})
}

fn invalid_params(message: impl Into<String>) -> Value {
    rpc_error(-32602, message)
}

fn error_outcome(id: Option<Value>, code: i32, message: &str) -> Outcome {
    Outcome {
        response: id.map(|id| {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": code, "message": message}
            })
        }),
        ..Outcome::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neume_package::{PackageRegistry, RegistryId};
    use std::path::PathBuf;

    fn empty_registry() -> RegistrySnapshot {
        PackageRegistry::new(RegistryId::new("test.neume.lsp").unwrap()).snapshot()
    }

    #[test]
    fn attached_foreign_provider_is_available_to_editor_diagnostics() {
        let root = neume_standard::standard().unwrap();
        let source = include_str!("../../../examples/small/effects/foreign_delay.neu");
        let ready = Document::with_runtime_providers(
            "file:///foreign.neu".to_owned(),
            1,
            source.to_owned(),
            root.packages(),
            root.runtime_providers(),
        );
        assert!(ready.diagnostics.is_empty(), "{:?}", ready.diagnostics);
        let detached = Document::new(
            "file:///foreign.neu".to_owned(),
            2,
            source.to_owned(),
            root.packages(),
        );
        assert!(
            detached
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic["code"] == "dsl.foreign-provider-missing")
        );
    }

    #[test]
    fn typed_holes_report_goals_and_offer_versioned_fills() {
        let source = "choose : Function[Integer, Integer]\nchoose(suggested) = (?count: Integer)\n";
        let document = Document::new(
            "file:///draft.neu".to_owned(),
            3,
            source.to_owned(),
            &empty_registry(),
        );
        assert_eq!(document.diagnostics[0]["code"], "dsl.hole-goal");
        assert_eq!(document.diagnostics[0]["severity"], 3);
        let point = position_for_byte(source, source.find("?count").unwrap());
        let hover = document.hover(point, &empty_registry());
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("suggested : Integer")
        );
        let actions = document.hole_actions(point, point);
        assert_eq!(
            actions[0]["edit"]["documentChanges"][0]["textDocument"]["version"],
            3
        );
        assert_eq!(
            actions[0]["edit"]["documentChanges"][0]["edits"][0]["newText"],
            "suggested"
        );
    }

    #[test]
    fn a_qualified_member_shows_its_type_without_renaming_other_members() {
        let source = "signature Length where\n    copies : Integer\nmodule A : Length where\n    copies = 2\nmodule B : Length where\n    copies = 3\nchosen = B.copies\n";
        let document = Document::new(
            "file:///score.neu".to_owned(),
            1,
            source.to_owned(),
            &empty_registry(),
        );
        assert!(document.diagnostics.is_empty());
        let point = position_for_byte(source, source.rfind("copies").unwrap() + 1);
        let hover = document.hover(point, &empty_registry());
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("B.copies : Integer")
        );
        assert!(document.rename(point, "repetitions").is_null());
    }

    struct ProjectIndexFixture {
        _directory: tempfile::TempDir,
        specification: PathBuf,
        lock: PathBuf,
        main: PathBuf,
        module: PathBuf,
    }

    fn project_index_fixture(module_source: &str) -> ProjectIndexFixture {
        let directory = tempfile::tempdir().expect("project index fixture directory");
        let modules = directory.path().join("modules");
        let extensions = directory.path().join("extensions");
        std::fs::create_dir(&modules).expect("module root is created");
        std::fs::create_dir(&extensions).expect("extension root is created");
        let module = modules.join("shared.neu");
        std::fs::write(&module, module_source).expect("module is written");
        std::fs::write(
            extensions.join("echo.wasm"),
            b"metadata-only component bytes",
        )
        .expect("component is written");
        std::fs::write(
            extensions.join("echo.toml"),
            "schema_version = 1\n[[transforms]]\nname = 'echo'\n[generator]\nname = 'pulse'\n",
        )
        .expect("manifest is written");
        let specification = directory.path().join("piece.neume-spec.toml");
        std::fs::write(
            &specification,
            "schema_version = 2\n\
             [[module_roots]]\n\
             id = 'project-modules'\n\
             path = 'modules'\n\
             license = 'MIT'\n\
             permissions = []\n\
             [[components]]\n\
             id = 'org.example.echo'\n\
             component = 'extensions/echo.wasm'\n\
             manifest = 'extensions/echo.toml'\n\
             license = 'Apache-2.0'\n\
             permissions = ['project-events']\n\
             [[native_packages]]\n\
             id = 'org.example.native'\n\
             version = '2.1.0'\n\
             application_build_sha256 = 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'\n\
             license = 'MIT'\n\
             capabilities = ['realize']\n\
             permissions = []\n",
        )
        .expect("specification is written");
        let lock = directory.path().join("piece.neume-lock.json");
        let resolved = neume_project::generate_lock(&specification).expect("project locks");
        neume_project::save_lock(&lock, &resolved).expect("lock is saved");
        let main = directory.path().join("main.neu");
        std::fs::write(&main, "import 'shared'\nanswer = shared_motif\n")
            .expect("main source is written");
        ProjectIndexFixture {
            _directory: directory,
            specification,
            lock,
            main,
            module,
        }
    }

    fn index_project(server: &mut Server, fixture: &ProjectIndexFixture, id: i64) -> Value {
        server
            .handle(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "neume/projectMetadata",
                "params": {
                    "specification": fixture.specification,
                    "lock": fixture.lock
                }
            }))
            .response
            .expect("project metadata response")
    }

    #[test]
    fn utf_sixteen_positions_round_trip() {
        let source = "@title \"𝄞\"\nlet motif = \"60\"\n";
        let byte = source.find("motif").unwrap();
        let position = byte_to_position(source, byte);
        assert_eq!(position, json!({"line": 1, "character": 4}));
        assert_eq!(
            position_to_byte(
                source,
                Position {
                    line: 1,
                    character: 4
                }
            ),
            Some(byte)
        );
    }

    #[test]
    fn compiler_diagnostic_is_published_with_version() {
        let document = Document::new(
            "file:///broken.neu".to_owned(),
            7,
            "let broken =\n".to_owned(),
            &empty_registry(),
        );
        let notification = publish_diagnostics("file:///broken.neu", &document);
        assert_eq!(notification["params"]["version"], 7);
        assert!(
            notification["params"]["diagnostics"]
                .as_array()
                .is_some_and(|diagnostics| !diagnostics.is_empty())
        );
    }

    #[test]
    fn published_parser_diagnostic_message_contains_its_remediation() {
        let document = Document::new(
            "file:///broken.neu".to_owned(),
            1,
            "voice lead on synth = \"60\" |>\n".to_owned(),
            &empty_registry(),
        );
        let message = document.diagnostics[0]["message"].as_str().unwrap();
        assert!(message.contains("Help:"), "message was {message:?}");
        assert!(
            message.contains("unbalanced quotes"),
            "message was {message:?}"
        );
    }

    #[test]
    fn project_metadata_request_reads_only_declarative_metadata() {
        let directory = tempfile::tempdir().unwrap();
        let specification = directory.path().join("piece.neume-spec.toml");
        std::fs::write(
            &specification,
            "schema_version = 2\n[[components]]\nid = 'missing'\ncomponent = 'missing.wasm'\nmanifest = 'missing.toml'\nlicense = 'MIT'\n",
        )
        .unwrap();
        let mut server = Server::new(empty_registry());
        let outcome = server.handle(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "neume/projectMetadata",
            "params": {"specification": specification}
        }));
        let response = outcome.response.expect("project metadata response");
        assert_eq!(response["result"]["lock_status"], "not_supplied");
        assert_eq!(
            response["result"]["specification"]["components"][0]["id"],
            "missing"
        );
    }

    #[test]
    fn local_definition_reference_and_rename_share_one_index() {
        let source = "id(x: T) = x\nanswer = id(7)\n";
        let document = Document::new(
            "file:///function.neu".to_owned(),
            1,
            source.to_owned(),
            &empty_registry(),
        );
        assert!(
            document.expanded.is_some(),
            "unexpected diagnostics: {:?}",
            document.diagnostics
        );
        let position = Position {
            line: 1,
            character: 10,
        };
        assert_eq!(
            document.definition(position, None)["uri"],
            "file:///function.neu"
        );
        assert_eq!(
            document.references(position, true).as_array().map(Vec::len),
            Some(2)
        );
        assert_eq!(
            document.rename(position, "apply")["changes"]["file:///function.neu"]
                .as_array()
                .map(Vec::len),
            Some(2)
        );
    }

    #[test]
    fn verified_project_indexes_unopened_imports_and_extension_metadata() {
        let fixture = project_index_fixture(
            "let shared_motif = \"60 64\"\nlet private_motif = \"67\"\nexport shared_motif\n",
        );
        let mut server = Server::new(empty_registry());
        let project = index_project(&mut server, &fixture, 1);
        assert_eq!(project["result"]["workspace_index"]["status"], "verified");
        assert_eq!(
            project["result"]["workspace_index"]["source_modules"][0]["files"][0]
                .as_object()
                .map(serde_json::Map::len),
            Some(2),
            "an indexed file projects one URI and one declaration list"
        );
        let wasm = &project["result"]["workspace_index"]["wasm_components"][0];
        assert_eq!(wasm["identity"], "org.example.echo");
        assert_eq!(wasm["kind"], "wasm_component");
        assert_eq!(wasm["version"]["manifest_schema"], 1);
        assert_eq!(wasm["license"], "Apache-2.0");
        assert_eq!(wasm["permissions"][0], "project-events");
        assert_eq!(wasm["trust"], "locked_requires_bounded_activation");
        assert_eq!(
            project["result"]["workspace_index"]["native_packages"][0]["trust"],
            "application_build_requirement"
        );

        let uri = workspace::file_uri(&fixture.main).unwrap();
        let source = std::fs::read_to_string(&fixture.main).unwrap();
        server.handle(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri,
                "languageId": "neume",
                "version": 1,
                "text": source
            }}
        }));
        assert_eq!(
            server.documents.len(),
            1,
            "the imported module stays unopened"
        );

        let completion = server
            .handle(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/completion",
                "params": {
                    "textDocument": {"uri": uri},
                    "position": {"line": 1, "character": 9}
                }
            }))
            .response
            .unwrap();
        let items = completion["result"]["items"].as_array().unwrap();
        assert!(items.iter().any(|item| item["label"] == "shared_motif"));
        assert!(!items.iter().any(|item| item["label"] == "private_motif"));
        assert!(items.iter().any(|item| {
            item["label"] == "echo"
                && item["data"]["projectExtension"]["trust"] == "locked_requires_bounded_activation"
        }));

        let definition = server
            .handle(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "textDocument/definition",
                "params": {
                    "textDocument": {"uri": uri},
                    "position": {"line": 1, "character": 10}
                }
            }))
            .response
            .unwrap();
        assert_eq!(
            definition["result"]["uri"],
            workspace::file_uri(&fixture.module.canonicalize().unwrap()).unwrap()
        );
        assert_eq!(definition["result"]["range"]["start"]["line"], 0);
    }

    #[test]
    fn intermediate_module_exports_filter_transitive_definitions() {
        let fixture = project_index_fixture(
            "import 'inner'\nlet outer_value = 3\nexport public_value, outer_value\n",
        );
        let inner = fixture.module.parent().unwrap().join("inner.neu");
        std::fs::write(
            inner,
            "let public_value = 1\nlet hidden_value = 2\nexport public_value, hidden_value\n",
        )
        .unwrap();
        let lock = neume_project::generate_lock(&fixture.specification).unwrap();
        neume_project::save_lock(&fixture.lock, &lock).unwrap();

        let mut server = Server::new(empty_registry());
        assert!(
            index_project(&mut server, &fixture, 1)
                .get("result")
                .is_some()
        );
        let source = std::fs::read_to_string(&fixture.main).unwrap();
        let program = neume_dsl::parse(&source).unwrap();
        let uri = workspace::file_uri(&fixture.main).unwrap();
        let definitions = server
            .workspace
            .as_ref()
            .unwrap()
            .imported_definitions(&uri, &program);
        let names = definitions
            .iter()
            .map(|definition| definition.word.text.as_str())
            .collect::<BTreeSet<_>>();
        assert!(names.contains("public_value"));
        assert!(names.contains("outer_value"));
        assert!(!names.contains("hidden_value"));
    }

    #[test]
    fn stale_or_malformed_project_never_replaces_last_good_index() {
        let fixture = project_index_fixture("let shared_motif = \"60\"\n");
        let mut server = Server::new(empty_registry());
        assert!(
            index_project(&mut server, &fixture, 1)
                .get("result")
                .is_some()
        );
        let before = server.workspace.as_ref().unwrap().projection().clone();

        std::fs::write(&fixture.module, "let changed = \"61\"\n").unwrap();
        let stale = index_project(&mut server, &fixture, 2);
        assert_eq!(stale["error"]["code"], -32020);
        assert_eq!(server.workspace.as_ref().unwrap().projection(), &before);

        let malformed = project_index_fixture("let broken =\n");
        let response = index_project(&mut server, &malformed, 3);
        assert_eq!(response["error"]["code"], -32021);
        assert_eq!(server.workspace.as_ref().unwrap().projection(), &before);
    }

    #[test]
    fn single_file_module_root_is_wired_into_existing_resolution() {
        let directory = tempfile::tempdir().unwrap();
        let vendor = directory.path().join("vendor");
        std::fs::create_dir(&vendor).unwrap();
        let module = vendor.join("shared.neu");
        std::fs::write(&module, "let shared = 1\n").unwrap();
        let specification = directory.path().join("piece.neume-spec.toml");
        std::fs::write(
            &specification,
            "schema_version = 2\n[[module_roots]]\nid = 'single'\npath = 'vendor/shared.neu'\nlicense = 'MIT'\n",
        )
        .unwrap();
        let lock_path = directory.path().join("piece.neume-lock.json");
        let lock = neume_project::generate_lock(&specification).unwrap();
        neume_project::save_lock(&lock_path, &lock).unwrap();
        let main = directory.path().join("main.neu");
        let source = "import 'shared'\nanswer = shared\n";
        std::fs::write(&main, source).unwrap();
        let mut server = Server::new(empty_registry());
        let response = server
            .handle(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "neume/projectMetadata",
                "params": {"specification": specification, "lock": lock_path}
            }))
            .response
            .unwrap();
        assert_eq!(response["result"]["workspace_index"]["status"], "verified");
        assert_eq!(
            response["result"]["workspace_index"]["source_modules"][0]["files"][0]["uri"],
            workspace::file_uri(&module.canonicalize().unwrap()).unwrap()
        );
        let uri = workspace::file_uri(&main.canonicalize().unwrap()).unwrap();
        server.handle(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri,
                "languageId": "neume",
                "version": 1,
                "text": source
            }}
        }));
        let definition = server
            .handle(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/definition",
                "params": {
                    "textDocument": {"uri": uri},
                    "position": {"line": 1, "character": 10}
                }
            }))
            .response
            .unwrap();
        assert_eq!(
            definition["result"]["uri"],
            workspace::file_uri(&module.canonicalize().unwrap()).unwrap()
        );
    }

    #[test]
    fn successful_lockless_inspection_clears_the_previous_workspace_index() {
        let fixture = project_index_fixture("let shared_motif = \"60\"\n");
        let mut server = Server::new(empty_registry());
        assert!(
            index_project(&mut server, &fixture, 1)
                .get("result")
                .is_some()
        );
        assert!(server.workspace.is_some());

        let response = server
            .handle(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "neume/projectMetadata",
                "params": {"specification": fixture.specification}
            }))
            .response
            .unwrap();
        assert_eq!(
            response["result"]["workspace_index"]["status"],
            "not_indexed"
        );
        assert!(server.workspace.is_none());
    }
}
