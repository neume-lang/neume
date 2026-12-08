# Application control

The *application port* gives a host revisioned access to one running Neume
application. A client can read the current source, apply an edit to an exact
revision, wait for the callback to adopt it, and then start playback.

Construct a `LiveApplicationPort` with the composition root, runtime boundary,
audio catalog, and endpoint publication. Negotiate application protocol `2.0`
before selecting operations. The negotiated response identifies the version,
command and query families, event channels, and resource limits. A client that
offers generation 1 alone receives `unsupported_protocol_version`.

## Commands and revisions

Every `ApplicationCommandEnvelope` carries the selected `version`, the
`expected_application_revision`, and a command with `family` and `request`.
Within `request`, `operation` selects the fields for that command.

| Family | Operation | Fields and revision requirements |
| --- | --- | --- |
| `document` | `open` | `label` for diagnostics and imports, and complete UTF-8 `source` |
| `document` | `replace` | `expected_document_revision` of the current draft and complete UTF-8 `source` |
| `document` | `apply_edits` | `expected_document_revision` of the current draft and a list of `edits` based on that exact source |
| `transport` | `play`, `stop` | The application revision in the envelope orders transport commands |
| `endpoint` | `write` | `expected_endpoint_revision`, the owner-defined `path`, and a typed `value` |

Open and edit compile a draft before submitting it to the runtime. Until
the callback acknowledges the change, the command reports `pending` with
the application `revision` and the submitted `document_revision`.
The application rejects further mutations while the source load is pending.
Once the callback commits, the sounding document and endpoint namespace
become available at their new owner revisions.

Realization and audio capabilities advertise read-only views. Session, mixer,
built-in synth, plugin, MIDI, browser input, recording, project, sharing, and
export families advertise `unavailable` in this port.

Rust palette clients can use `neume_app::actions::ACTION_CATALOG` to discover
stable action IDs and arguments. Evaluate `ActionDefinition::availability`
with `ActionSurface::Application` and the current context to get the supported
actions and reasons. A `TransportAction` route converts into a
`TransportCommand` for the same revision-checked envelope. The catalog
currently provides typed play and stop routes.

## Read and edit source

The `document` view exposes the draft, compiled, and sounding revision
identities. The draft is the text the author is working on. The compiled
revision passed application compilation. The sounding revision reached the
callback. An invalid draft remains readable with its diagnostic location when
available. The prior compiled and sounding revisions remain readable.

A source edit expresses a half-open byte range with `start`, `end`, and
`replacement`. Equal endpoints insert at that byte. All ranges refer to the
unmodified draft, so a batch can be assembled in any order. The model accepts
up to 4 MiB of source and 4,096 edits in a batch. Invalid UTF-8 boundaries,
overlaps, and stale revisions leave the draft unchanged.

Native and portable hosts use `neume_app::source_document` for the command
payloads and retained source views. The host compiles the returned draft and
reports when its renderer has taken up that revision. The WebAssembly
fixture checks that an invalid draft still leaves the previous source
available in the sounding view.

For `document_text`, request `source` as `draft`, `compiled`, or `sounding`,
the exact `document_revision`, a UTF-8 byte `offset`, and `limit_bytes` from
4 to 65,536. Read again at `next_offset` until the field is `null`. A newer
retained revision returns a stale document error, so one read sequence can
stay pinned to the same source.

## Queries and subscriptions

`ApplicationQueryEnvelope` selects one `view`, with `request` where the view
needs parameters. The result carries the projection's `view` and `data`.

| View | Owner and bounds |
| --- | --- |
| `application` | Current application revision, endpoint revision, and package registry identity |
| `document`, `document_text` | Source identities and revision-pinned UTF-8 chunks |
| `transport` | Play state, tick, and tempo. The view's revision is the application precondition for play and stop. |
| `audio` | Runtime block count, dropout count, stereo peaks, and callback CPU fraction |
| `endpoints` | Descriptors in canonical path order, pinned to the endpoint revision |
| `diagnostics` | Messages in publication order, pinned to the application revision |
| `realizations` | Selected realization projections pinned to the sounding document revision |
| `realization_details` | `derivation` or `provenance` for `realization_index`, with `page` pinned to the same sounding document revision |
| `changes` | Retained application changes after `after_revision` on channel `application` |

Paged reads take `expected_revision`, `offset`, and `limit`. The server returns
up to 64 records and 256 KiB of encoded record bytes, with the next record
index in `next_offset`. A record that cannot fit by itself returns
`projection_item_too_large`. `changes` takes `channel`, `after_revision`, and
`limit`. Continue after the last returned change's revision.

Use the `application` channel for subscriptions. The default retained history
holds 256 changes and each client queue holds 64. A connection holds one
application subscription. If a query or subscriber returns `resync_required`,
reread the owner views and subscribe after the new application revision.
A terminal resync releases the old subscription. Unsubscribing, disconnecting,
or closing the connection also releases its slot.

## Local JSON-RPC adapter

`JsonRpcApplicationDispatcher` authenticates a connection before dispatching
decoded requests. The transport supplies a verified origin and bearer
credentials out of band. The dispatcher accepts local process and loopback
origins with a matching bearer.

`serve_stdio` runs one connection over the bounded Content-Length framing
shared with the language server. EOF and I/O errors release its subscription.
An authentication failure returns a permission error before any frames are read.

`WebSocketApplicationConnection` works with complete messages from an
established WebSocket transport. The caller owns the handshake, masking,
fragment assembly, and socket I/O. Configure the host to limit reassembled
messages to 8 MiB before passing them to Neume. The adapter accepts JSON-RPC
text messages, echoes ping payloads in pong, and releases the subscription on
close, disconnect, or drop. [WebSocket protocol](https://www.rfc-editor.org/rfc/rfc6455.html#section-5)

Both adapters accept one JSON-RPC request object per message. String request
IDs accept up to 256 UTF-8 bytes. A valid notification omits `id` and receives
no reply. A malformed JSON payload produces a parse error on that message.
The WebSocket adapter closes on invalid UTF-8, a binary message, or an
oversized message. [JSON-RPC 2.0 request and response rules](https://www.jsonrpc.org/specification)

| Method | `params` fields |
| --- | --- |
| `neume/negotiate` | `versions`, an array of offered `{ "major": 2, "minor": 0 }` pairs |
| `neume/command` | `version`, `expected_application_revision`, and typed `command` |
| `neume/query` | `version` and typed `query` |
| `neume/subscribe` | `version`, `channel`, and `after_revision` |
| `neume/poll` | Stdio only. Takes `version` and `subscription_id` and returns `change`, `pending`, or `resync_required`. |
| `neume/unsubscribe` | `version` and `subscription_id` |

On WebSocket, send the request reply before draining notifications. At each
host control tick, call `next_outgoing` when the writer can accept another
message. It yields at most one `neume/change` notification with
`subscription_id` and `delta`, or one terminal `neume/resync_required`
notification with `subscription_id` and `dropped_updates`. The bounded
application queue retains changes while a writer waits. For catch-up,
query the `changes` view.

For example, reading the transport view uses the same fields as a Rust
`ApplicationQueryEnvelope`.

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "neume/query",
  "params": {
    "version": { "major": 2, "minor": 0 },
    "query": { "view": "transport" }
  }
}
```

Application errors include a stable `error.data.kind`. Stale-command errors
carry `current_application_revision`, `current_document_revision`, or
`current_endpoint_revision` for the owner whose precondition failed.

[Map a transport or mixer control over OSC](osc-control-input.md).
The [application port tests](https://github.com/neume-lang/neume/blob/main/crates/neume-control/tests/application_port.rs)
exercise negotiation, owner revisions, realization evidence, and resync.
