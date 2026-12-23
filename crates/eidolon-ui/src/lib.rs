//! Core Eidolon UI shell powered by the shadcn **Lyra** e-ink design system:
//! Home Library (Grid & List), Quick Controls Sheet, Search Keyboard, Book
//! Detail Dialog, Phase 3/4 workspaces, and the Phase 0 Kobo Sage Hardware Bench.

pub mod components;
pub mod render;
pub mod state;

pub use state::{Action, AppSignal, EidolonApp, LibraryViewMode, Overlay, Screen};
