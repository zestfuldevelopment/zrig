//! The recordings name a workspace `/work`, which is on no computer that runs the
//! tests. The adapter looks at the real folder, so it gets an empty one, and the tests
//! and the recordings still see `/work`.

use super::*;
use std::path::Path;
use zrig_provider::{CapabilityRecord, Connection, Output};

const SHOWN: &str = "/work";

struct AtWork {
    connection: Box<dyn Connection>,
    real: String,
}

/// The empty folder, with no link in its path.
fn real() -> PathBuf {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).canonicalize();
    tmp.expect("folder").join("replay-work")
}

/// Connects in the empty folder instead of `/work`.
pub fn connect(codex: &Codex, run: RunId, open: &OpenSession) -> Box<dyn Connection> {
    assert_eq!(open.cwd, Path::new(SHOWN));
    let real = real();
    fs::create_dir_all(&real).expect("folder");
    let mut open = open.clone();
    open.cwd.clone_from(&real);
    Box::new(AtWork {
        connection: codex.connect(run, &open),
        real: real.to_str().expect("UTF-8 path").into(),
    })
}

/// Every text that is the folder `from`, or a path in it, names `to` instead.
fn renamed(value: Value, from: &str, to: &str) -> Value {
    let text = |text: String| match text.strip_prefix(from) {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => format!("{to}{rest}"),
        _ => text,
    };
    match value {
        Value::String(value) => Value::String(text(value)),
        Value::Array(items) => {
            let items = items.into_iter();
            items.map(|item| renamed(item, from, to)).collect()
        }
        Value::Object(fields) => {
            let fields = fields.into_iter();
            fields
                .map(|(name, field)| (text(name), renamed(field, from, to)))
                .collect()
        }
        other => other,
    }
}

/// Names the real folder in provider messages, one on each line. Twice gives the same
/// as once, also in a checkout below a real `/work`.
pub fn located(messages: &str) -> String {
    let real = real();
    let real = real.to_str().expect("UTF-8 path");
    let line = |line: &str| match serde_json::from_str(line) {
        Ok(message) => renamed(renamed(message, real, SHOWN), SHOWN, real).to_string(),
        Err(_) => line.to_owned(),
    };
    messages.lines().map(|text| line(text) + "\n").collect()
}

impl AtWork {
    /// Shows `/work` again in what the adapter put out.
    fn shown(&self, new: Vec<Output>, out: &mut Vec<Output>) {
        let shown = |value: Value| renamed(value, &self.real, SHOWN);
        out.extend(new.into_iter().map(|output| match output {
            Output::Write(bytes) => {
                let message = shown(serde_json::from_slice(&bytes).expect("JSON"));
                Output::Write(format!("{message}\n").into_bytes())
            }
            Output::Event(event) => {
                let event = shown(serde_json::to_value(event).expect("event"));
                Output::Event(serde_json::from_value(event).expect("event"))
            }
            other => other,
        }));
    }
}

impl Connection for AtWork {
    fn run(&self) -> RunId {
        self.connection.run()
    }

    fn capabilities(&self) -> &CapabilityRecord {
        self.connection.capabilities()
    }

    fn opening(&self) -> bool {
        self.connection.opening()
    }

    fn start(&mut self, out: &mut Vec<Output>) {
        let mut new = Vec::new();
        self.connection.start(&mut new);
        self.shown(new, out);
    }

    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        let mut new = Vec::new();
        self.connection.operate(op, operation, &mut new);
        self.shown(new, out);
    }

    /// Whole messages may name `/work`. A part of one must have gone through
    /// [`located`] already.
    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        let input = match input {
            Input::Stdout(bytes) => match std::str::from_utf8(&bytes) {
                Ok(text) if text.ends_with('\n') => Input::Stdout(located(text).into_bytes()),
                _ => Input::Stdout(bytes),
            },
            other => other,
        };
        let mut new = Vec::new();
        self.connection.receive(input, &mut new);
        self.shown(new, out);
    }
}
