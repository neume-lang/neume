# neume-jsonrpc

The Neume language server and live control service both send JSON in frames
with a `Content-Length` header. Use `read_message` and `write_message` for
a `serde_json::Value`. Use `read_payload` if you want the bounded body
as bytes.

Give the reader an explicit body limit. It checks that limit before
allocating the body, also bounds the aggregate header size and number of
rows, and rejects duplicate or malformed lengths. A clean EOF before
the first header returns `Ok(None)`. The writer emits a complete frame and
flushes it.

The source has runnable tests for valid framing and malformed input. This
crate is a workspace dependency of the servers. The servers supply method
dispatch and application behavior.
[Framing API and tests](src/lib.rs) ·
[Language server transport](../../book/src/reference/language-server.md)

[MIT license](../../LICENSE)
