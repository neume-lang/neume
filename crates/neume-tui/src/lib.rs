//! neume terminal user interface.
//!
//! This crate ships the `neume-tui` binary, which boots a two-mode
//! interactive editor / performance surface for neume programs.
//!
//! The crate is split into:
//!
//! - [`app`]: the long-lived application state.
//! - [`event`]: a crossterm-backed input pump.
//! - [`theme`]: the palette and role-mapping primitives every widget
//!   draws against.
//! - [`widgets`]: the individual panels.
//! - [`modes`]: the composition and improv layouts.
//! - [`commands`]: the ex-style command registry.
//! - [`bridge`]: the typed snapshot the UI thread reads and the
//!   command channel it writes through.

#![doc(html_root_url = "https://docs.rs/neume-tui/0.3.0")]

pub mod app;
pub mod bridge;
pub mod commands;
pub mod completion;
pub mod event;
pub mod highlight;
pub mod highlight_foreign;
pub mod keymap;
pub mod language_view;
pub mod modes;
pub mod playback_highlight;
pub mod realization_editor;
pub mod structure_view;
pub mod theme;
pub mod widgets;

pub use app::{App, AppError, Focus};
pub use bridge::snapshot::Mode;
pub use event::{InputEvent, event_thread};
pub use language_view::{LanguageMenu, LanguageView, all_views};
