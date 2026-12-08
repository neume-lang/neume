# neume-control

`neume-control` lets a client inspect and control a running Neume application.
It defines the protocol for score edits, transport, queries, and subscriptions.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

The application keeps separate revisions for the draft, compiled score,
and sounding score. Submit edits against the draft revision you read.
If it changed while you were editing, fetch the newer draft before
resubmitting.

## Highlights

- Document edits pinned to an exact draft with separate compiled and sounding revisions.
- Playback commands and endpoint writes checked against owner revisions.
- Source replacement published when the runtime callback confirms it.
- Bounded subscriptions with catch-up and terminal resynchronization.

## Use

Start by negotiating `APPLICATION_PROTOCOL_VERSION` with the port created by
your host. Use `ApplicationQueryEnvelope` for a query and
`ApplicationCommandEnvelope` for a change. A command can check both the
application and the relevant owner's revision, e.g. the endpoint revision
when you set a synth parameter.

For a local stdio client, use `serve_stdio` with Content-Length messages.
A host with an established WebSocket transport can use
`WebSocketApplicationConnection` for text requests and bounded notifications.
The application-port tests construct a separate client and server and check
the replies, including failure and subscription cases.
[Independent client tests](tests/application_port.rs)

## Boundaries

The application assembly owns scheduling. `neume-live` handles the sounding
session and transport. Supply an authenticated connection and, for WebSockets,
handle the handshake and framing in the transport host.

## Documentation

See the [application control reference](../../book/src/reference/application-control.md)
for request shapes, owner revisions, and error handling.

[MIT license](../../LICENSE)
