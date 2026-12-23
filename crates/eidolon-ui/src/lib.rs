//! Core Eidolon UI shell: Home Library (Grid & List), Quick Controls Drawer,
//! Search Keyboard, Book Detail Sheet, Phase 3/4 Previews, and the Phase 0
//! Kobo Sage Hardware Probe & E-Ink Refresh Benchmark.

pub mod render;
pub mod state;

pub use state::{Action, AppSignal, EidolonApp, LibraryViewMode, Overlay, Screen};
