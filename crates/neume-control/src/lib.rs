//! Revisioned live application commands, queries, and bounded subscriptions.

#![doc(html_root_url = "https://docs.rs/neume-control/0.2.0")]

// The implementation is split into focused owner and protocol modules.
mod application;
mod jsonrpc;
mod protocol;
mod source_document;
mod transport;

pub use application::*;
pub use jsonrpc::*;
pub use protocol::*;
pub use source_document::{
    ApplicationDocumentChunk, ApplicationDocumentRead, ApplicationDocumentSnapshot,
    ApplicationDraftDiagnostic, ApplicationSourceEdit, ApplicationSourceKind,
    ApplicationSourceVersion, MAX_DOCUMENT_READ_BYTES, MAX_SOURCE_LABEL_BYTES,
};
pub use transport::{
    MAX_APPLICATION_MESSAGE_BYTES, WebSocketApplicationConnection, WebSocketInput, WebSocketOutput,
    serve_stdio,
};
