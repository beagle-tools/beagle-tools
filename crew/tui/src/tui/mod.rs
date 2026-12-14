//! The crew TUI: `beagle crew` on a terminal (`crew/docs/tui.md`). What it
//! reuses and why: `crew/docs/research/tui.md`.
//!
//! ```text
//! refresh thread: Crew::view() every 2 s, or at once when poked ──▶ CrewView
//!                                                                     │
//! UI thread: keys ▶ draw ◀── latest() ────────────────────────────────┘
//! ```
//!
//! The UI never waits on Rex or scout: building a view shells out per lead
//! (the live checks in [`crate::lead::Crew::status`]), so it runs on its own
//! thread with its own ports.

pub mod data;
pub mod refresh;

pub use data::{CrewView, LeadDetail, TaskLine, Watcher, WorkerView};
pub use refresh::Refresher;
