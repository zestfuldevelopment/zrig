//! A synthetic session, built one checkpoint at a time.
#![allow(dead_code)]

use std::time::{Duration, Instant};

use zrig_terminal::view::*;
use zrig_terminal::{Action, App, Key, Screen, Untrusted};

pub fn text(s: &str) -> Untrusted {
    Untrusted::new(s)
}

pub fn ids() -> impl FnMut() -> String + 'static {
    let mut n = 0;
    move || {
        n += 1;
        format!("cmd-{n}")
    }
}

pub fn choice(id: &str, label: &str) -> Choice {
    Choice {
        id: Id::new(id),
        label: text(label),
    }
}

pub fn item(id: &str, body: Body) -> Item {
    Item {
        id: Id::new(id),
        body,
    }
}

pub fn message(id: &str, author: Author, s: &str, complete: bool) -> Item {
    item(
        id,
        Body::Message {
            author,
            text: text(s),
            complete,
        },
    )
}

pub fn tool(status: ToolStatus, output: &str) -> Item {
    item(
        "tool-1",
        Body::Tool {
            name: text("shell"),
            input: text("cargo test --workspace"),
            output: text(output),
            status,
        },
    )
}

pub fn pending() -> RequestState {
    RequestState::Pending {
        answerable: Availability::Available,
    }
}

pub fn decided(answer: &str, actor: &str, receipt: Receipt) -> RequestState {
    RequestState::Decided {
        answer: text(answer),
        actor: text(actor),
        receipt,
    }
}

pub fn approval() -> Request {
    Request {
        id: Id::new("req-1"),
        revision: 1,
        kind: RequestKind::Approval,
        prompt: text("Run this command?"),
        operation: Some(text("rm -rf ./build")),
        scope: Some(text("this one command")),
        options: vec![choice("once", "Approve once"), choice("no", "Decline")],
        free_text: false,
        state: pending(),
    }
}

pub fn question() -> Request {
    Request {
        id: Id::new("req-2"),
        revision: 1,
        kind: RequestKind::Question,
        prompt: text("Which branch should I use?"),
        operation: None,
        scope: None,
        options: vec![choice("main", "main")],
        free_text: true,
        state: pending(),
    }
}

/// The view while `approval()` waits.
pub fn waiting() -> View {
    let mut v = View::new("session-1");
    v.cursor = 7;
    v.turn = Turn::Running;
    v.items = vec![
        message("m1", Author::User, "Clean the build directory.", true),
        message("m2", Author::Assistant, "I will remove it.", true),
        item("r1", Body::Request(Id::new("req-1"))),
    ];
    v.requests = vec![approval()];
    v
}

/// Named checkpoints of one turn, including every unhappy state.
pub fn checkpoints() -> Vec<(&'static str, View)> {
    let mut out = Vec::new();
    let mut v = View::new("session-1");
    out.push(("01-empty", v.clone()));

    v.cursor = 3;
    v.turn = Turn::Running;
    v.items = vec![
        message("m1", Author::User, "Clean the build directory.", true),
        message("m2", Author::Assistant, "I will remo", false),
    ];
    out.push(("02-streaming", v.clone()));

    let mut v = waiting();
    out.push(("03-approval", v.clone()));

    v.sync = Sync::Gap;
    out.push(("04-gap", v.clone()));
    v.sync = Sync::Stale;
    out.push(("05-stale", v.clone()));
    v.sync = Sync::Current;
    v.link = Link::Disconnected;
    out.push(("06-disconnected", v.clone()));
    v.link = Link::Revoked;
    out.push(("07-revoked", v.clone()));
    v.link = Link::Connected;

    v.cursor = 9;
    v.requests[0].state = decided("Approve once", "phone", Receipt::Waiting);
    v.items.push(tool(ToolStatus::Running, "running 3 tests\n"));
    out.push(("08-decided", v.clone()));

    v.interrupt = Interrupt::Requested;
    out.push(("09-interrupt-requested", v.clone()));
    v.interrupt = Interrupt::Acknowledged;
    out.push(("10-interrupt-acknowledged", v.clone()));
    v.interrupt = Interrupt::Unresolved;
    v.unresolved = vec![text("cargo test --workspace")];
    v.items[3] = tool(ToolStatus::Unresolved, "running 3 tests\n");
    out.push(("11-unresolved", v.clone()));

    v.interrupt = Interrupt::None;
    v.unresolved.clear();
    v.turn = Turn::Idle;
    v.can_interrupt = Availability::NotNow;
    v.items.push(item(
        "u1",
        Body::Unsupported {
            kind: text("example.new-event"),
            disables_controls: true,
        },
    ));
    v.can_submit = Availability::UnknownEvent;
    out.push(("12-unsupported", v.clone()));

    let mut v = View::new("session-1");
    v.cursor = 12;
    v.turn = Turn::Running;
    v.items = vec![item("r2", Body::Request(Id::new("req-2")))];
    v.requests = vec![question()];
    out.push(("13-question", v));
    out
}

pub fn describe(actions: &[Action]) -> String {
    actions
        .iter()
        .map(|a| match a {
            Action::Decide {
                request,
                revision,
                option,
            } => format!(
                "decide {} rev {revision} {}",
                request.as_wire(),
                option.as_wire()
            ),
            Action::AnswerText { request, revision } => {
                format!("answer-text {} rev {revision}", request.as_wire())
            }
            Action::Submit => "submit".to_string(),
            Action::Interrupt => "interrupt".to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn screen_text(screen: &Screen) -> String {
    screen
        .rows
        .iter()
        .map(|r| format!("{}\n", r.text.trim_end()))
        .collect()
}

/// Presses keys slowly enough that the person could have read the screen, with
/// a redraw after each, and collects what was sent.
pub struct Person {
    pub now: Instant,
}

impl Person {
    pub fn new(app: &mut App) -> Self {
        let now = Instant::now();
        app.frame(now);
        Self { now }
    }

    pub fn press(&mut self, app: &mut App, keys: &[Key]) -> Vec<Envelope> {
        let mut sent = Vec::new();
        for key in keys {
            self.now += Duration::from_secs(1);
            sent.extend(app.key(*key, self.now).send);
            app.frame(self.now);
        }
        sent
    }
}
