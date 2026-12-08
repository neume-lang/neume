//! Interaction state for the TUI source-completion menu.

use neume_app::completion::{
    COMPLETION_PROTOCOL_VERSION, CompletionRecord, CompletionResponse, SourceCompletionContext,
    contextual_completion_response,
};
use neume_dsl::Program;
use neume_package::RegistrySnapshot;

/// Selection queued by the TUI for source insertion/editor handling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionSelection {
    /// Zero-based row selected in the response.
    pub index: usize,
    /// Complete package-authored completion metadata.
    pub record: CompletionRecord,
}

/// Stateful TUI completion menu backed by an immutable registry snapshot.
#[derive(Clone, Debug)]
pub struct SourceCompletionState {
    context: SourceCompletionContext,
    response: CompletionResponse,
    selected: usize,
    open: bool,
    pending: Option<CompletionSelection>,
}

impl Default for SourceCompletionState {
    fn default() -> Self {
        Self {
            context: SourceCompletionContext::default(),
            response: CompletionResponse {
                version: COMPLETION_PROTOCOL_VERSION,
                items: Vec::new(),
            },
            selected: 0,
            open: false,
            pending: None,
        }
    }
}

impl SourceCompletionState {
    /// Mutable typed cursor context supplied by elaboration/analysis.
    pub const fn context_mut(&mut self) -> &mut SourceCompletionContext {
        &mut self.context
    }

    /// Current typed cursor context.
    #[must_use]
    pub const fn context(&self) -> &SourceCompletionContext {
        &self.context
    }

    /// Requery package metadata for the active program and open the menu.
    pub fn open(&mut self, registry: &RegistrySnapshot, program: Option<&Program>) {
        self.response = contextual_completion_response(registry, program, &self.context);
        self.selected = 0;
        self.open = !self.response.items.is_empty();
    }

    /// Close the menu without accepting a record.
    pub const fn close(&mut self) {
        self.open = false;
    }

    /// Whether the menu currently owns input.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Current response records.
    #[must_use]
    pub const fn response(&self) -> &CompletionResponse {
        &self.response
    }

    /// Zero-based menu selection.
    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    /// Move selection toward the beginning.
    pub const fn select_previous(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Move selection toward the end.
    pub fn select_next(&mut self) {
        if !self.response.items.is_empty() {
            self.selected = (self.selected + 1).min(self.response.items.len() - 1);
        }
    }

    /// Queue the selected metadata record for the editor/host.
    pub fn accept_selected(&mut self) -> Option<CompletionSelection> {
        let record = self.response.items.get(self.selected)?.clone();
        let selection = CompletionSelection {
            index: self.selected,
            record,
        };
        self.pending = Some(selection.clone());
        self.open = false;
        Some(selection)
    }

    /// Drain one accepted source-completion record.
    pub const fn take_pending(&mut self) -> Option<CompletionSelection> {
        self.pending.take()
    }
}
