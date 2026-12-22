//! Terminal view of a zrig session: see `docs/design/terminal.md`.

mod app;
mod layout;
mod paint;
mod plain;
mod run;
mod text;
pub mod view;

pub use app::{Action, App, Effect, Key, REQUEST_DWELL, SELECTION_DWELL, Screen, actions};
pub use layout::{GUTTER, MIN_WIDTH, Row, Style};
pub use paint::paint;
pub use plain::{HELP, Line, Plain};
pub use run::{Session, Update, Updates, can_be_interactive, interactive, plain};
pub use text::{Measure, Untrusted};
