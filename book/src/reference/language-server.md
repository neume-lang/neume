# Language server

`neume-lsp` provides diagnostics, name lookup, and other Language Server
Protocol operations for `.neu` files. It reads JSON-RPC on standard input
and writes responses and notifications on standard output. Both directions
use `Content-Length` framing.

Run the server from a workspace checkout:

```console
cargo run -p neume-lsp
```

[Install the VS Code extension](../how-to/install-vscode-extension.md)

## Compiler ownership

The server delegates source meaning to the same components used by the Neume
command line application:

| Editor feature | Source of truth |
| --- | --- |
| Syntax diagnostics and syntax tokens | `neume-grammar` |
| Typed package diagnostics | `neume-dsl` elaboration |
| Hover types and semantic identity | elaborated core expressions and their stable IDs |
| Package completion and help | the immutable application `PackageRegistry` snapshot |
| Project specification metadata | `neume-project` normalization and lock verification |
| Project module resolution | `neume-dsl::resolver` local-then-root path law |
| Unopened project source index | pure LSP projection over verified locked roots and `neume-grammar` syntax |
| Formatting | the canonical `neume-dsl` unparser |
| Local definitions and occurrences | the parsed tree-sitter syntax tree |

The language server reads package IDs, versions, component keys, parameters,
applicability, remedies, sources, and modeling limits from validated package
contracts.

## Document synchronization

The server advertises whole-document synchronization. Clients send
`textDocument/didOpen` when a document becomes active and
`textDocument/didChange` with the complete new source after an edit.
`textDocument/didClose` releases the retained parse state and publishes an
empty diagnostic set.

Diagnostics include the client document version. Ranges use UTF-16 code units,
as required by the Language Server Protocol. Syntax failures use the stable
Neume parser diagnostic code. Typed elaboration failures retain package
applicability, remediation, and partial expanded-core details in the
diagnostic `data` field.

The same diagnostics report mismatched effect rows and instance interfaces,
missing operation clauses, invalid forwarding lists, incompatible handler
layers, and scoped instances that escape. They also cover state updates,
resumption limits, MIDI mappings, and ambiguous effect rows at calls and masks.
For `effect ... using NAME`, a missing name or incompatible elaborator type
is reported at the declaration or request. The existing `using` keyword
and elaborator name are highlighted in the source editor.
The language server checks foreign handlers against the runtime providers
attached by its application. It reports missing provider keys and incompatible
operation signatures when checking a score.
On a failed effect law check, the editor marks the `check law` line
and shows the handler, first counterexample, and differing results.
[Checked effect rows and handlers](checked-effects.md)

The standard diagnostic `message` also includes every parser hint or typed
remediation as a `Help:` line. Editor Problems views and assistive tools can display the advice through
the standard LSP message field.

## Hover

`textDocument/hover` reports an inferred structural type and stable core
identity for an elaborated local definition. A hover over an installed
package component reports:

- the stable component key and owning package;
- the package-authored summary;
- the applicability statement;
- the recommended remediation; and
- named parameters with their value kinds and required status.

The stable core ID lets clients correlate a source term with later compiler
views even when formatting moves the source range.

Hover over a typed hole to see its goal and the names in scope. The
server also reports the goal as an informational diagnostic. Its quick
fixes can fill the selected occurrence with a name of the matching type.
Each edit targets the document version whose types were checked.
[Typed holes](typed-definitions.md#typed-holes)

Open `examples/drafts/typed-holes.neu` to try the hover and quick fix
before filling either blank. To rehearse a failing law, use the changed
mapping in the effect guide and open the edited score. Read the
counterexample on the corresponding `check law` line.
[Fill a typed hole](typed-definitions.md#typed-holes) ·
[Check a mapping before accepting it](../how-to/rehearse-effect-handlers.md#check-a-mapping-before-accepting-it)

## Completion

`textDocument/completion` combines local declarations with component records
from `neume_package::completion_items`. An explicit `use` declaration narrows
package suggestions to the active packages. Completion records include their
package and component identities plus the registry revision in `data`.

The insertion spelling follows the source import:

- an exposed component inserts its short name;
- a non-exposed component inserts `alias.component`; and
- a component from registry-wide discovery inserts its short name so the
  composer can decide which package import to add.

The server emits named component parameters as snippets and puts applicability
and bridge requirements in the completion detail.

After a verified project has been indexed, completion also includes public
declarations from directly or transitively imported unopened modules. An
explicit `export` list filters that surface by the existing DSL resolver law.
Locked WebAssembly transform and generator names appear with their locked
component metadata and an explicit `activation required` label. Locking a
component does not prove that the bounded host accepted or activated it.

## Navigation and refactoring

The following standard requests operate on declarations and references:

- `textDocument/definition`
- `textDocument/references`
- `textDocument/rename`

Rename validates the new spelling against Neume identifier rules and returns
one workspace edit for every indexed occurrence. The server does not rename a
token unless the selected name resolves to a declaration in that document.

For a verified project, definition lookup follows imports into unopened files
under locked module roots. Local definitions retain precedence. The returned
location uses a file URI, so your editor can open the target even when its
path contains spaces or reserved URI characters.
References and rename remain document-local because an unopened-file edit
needs a separate revision and write transaction. An editor must not present
those two document-local operations as complete workspace results.
Hover shows the type of a qualified typed module member. Rename and
reference search skip member names shared across typed modules and their
signatures. Edit those declarations and uses together in source.

## Formatting

`textDocument/formatting` parses the current document and delegates the result
to the canonical Neume unparser. Invalid documents receive no formatting edit,
which prevents a recovery tree from rewriting incomplete music while a
composer is typing.

## Semantic tokens

`textDocument/semanticTokens/full` classifies namespaces, types, functions,
variables, parameters, strings, numbers, and symbols. Declaration tokens carry
the standard `declaration` modifier. Token positions and lengths use UTF-16
coordinates.

## Package help extension

The custom request `neume/packageHelp` exposes validated package contracts.
Pass either a package ID or a stable component key:

```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "method": "neume/packageHelp",
  "params": {
    "package": "org.neume.tonal.western"
  }
}
```

The result identifies the registry and revision, then returns matching package
documentation, components, provenance sources, and modeling limits. A request
without a package or component filter returns every installed package in
canonical registry order.

## Project metadata extension

The custom request `neume/projectMetadata` inspects a declarative project
specification without starting an audio runtime or WebAssembly engine. Pass an
absolute or server-resolvable specification path and, optionally, a lock path:

```json
{
  "jsonrpc": "2.0",
  "id": 8,
  "method": "neume/projectMetadata",
  "params": {
    "specification": "/music/piece.neume-spec.toml",
    "lock": "/music/piece.neume-lock.json"
  }
}
```

Without `lock`, the result contains the normalized specification,
`"lock_status": "not_supplied"`, and `"lock": null`. Referenced modules,
components, profiles, assets, and adapters may be absent because this form
reads metadata only. With `lock`, the server verifies the specification and
every referenced local byte, then returns the canonical resolved lock with
`"lock_status": "verified"`.

A verified request also prepares a pure derived `workspace_index`. It scans
only `.neu` files declared by locked module roots, parses them with the
shared grammar, and keys results by the existing root identity and file URI.
It calls the public DSL resolver for local-then-root import selection. The LSP
does not own a project schema, module resolver, extension registry, activation
host, or mutable project truth.

The projection separates the three extension levels:

- `source_modules` report root identity, URI origin, content digest, license,
  permissions, project-source trust, and indexed file declarations;
- `wasm_components` report locked paths and digests, ABI and manifest
  versions, capabilities, license, permissions, and
  `locked_requires_bounded_activation`; and
- `native_packages` report exact package version, application-build digest,
  capabilities, license, permissions, and
  `application_build_requirement`.

For the outcome of WebAssembly activation, read
`neume-ext::ActivatedExtensionMetadata` after host preparation succeeds.

Index replacement is atomic. A stale lock, malformed lock, malformed module,
content change during preparation, or symbolic link rejects the candidate
index and retains the last good projection. A locked directory root indexes
its `.neu` descendants. A locked `.neu` file root indexes exactly that file
and uses its parent for the existing resolver's search step; an undeclared
sibling never enters the index. A metadata-only request without a lock returns
`workspace_index.status = "not_indexed"`, does not read module content, and
clears a previously derived workspace index so symbols cannot leak between
projects.

Initialization advertises this request as
`capabilities.experimental.neumeProjectMetadata = true` and
`capabilities.experimental.neumeProjectIndex = true`. Project and lock
inspection delegates to `neume-project`, which has no audio, Wasmtime, UI, or
protocol dependency. Source indexing stays in the LSP process and does not
instantiate Wasmtime or mutate the project.

## Protocol verification

The `neume-lsp` integration suite launches the compiled server as a child
process. It performs a framed standard input and output session covering
initialization, diagnostics, hover, completion, definition, references,
rename, formatting, semantic tokens, package help, project metadata, unopened
import navigation, locked extension completion, stale and malformed lock
rejection, shutdown, and exit.

Repository protocol tests do not constitute a screen reader test. See the
[accessibility status](./accessibility.md) for the tested contract and the
external acceptance work that remains.
