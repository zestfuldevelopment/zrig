//! Terminal view of a zrig session: see `docs/design/terminal.md`.

mod answered;
mod app;
mod choices;
mod client;
#[cfg(feature = "dump")]
mod dump;
mod input;
mod layout;
mod paint;
mod paths;
mod plain;
mod restart;
mod run;
mod text;
mod unknown;
mod usage;

pub use app::{App, Effect, Key, REQUEST_DWELL, SELECTION_DWELL, Screen};
pub use client::{Client, Note, Reaction};
pub use layout::{GUTTER, Here, MIN_WIDTH, Row, Style, was_unanswered};
pub use paint::paint;
pub use plain::{HELP, Line, Plain};
pub use run::{
    Deliver, Incoming, Read, Session, can_be_interactive, forget_typed, interactive, plain,
    print_stopped, read_stopped,
};
pub use text::{Measure, hanging};
pub use zrig_core;
