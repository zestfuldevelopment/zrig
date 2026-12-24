//! A synthetic host: canonical states and the frames that carry them.
#![allow(dead_code)]

use std::time::{Duration, Instant};

use zrig_terminal::zrig_core::digest;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Client, Here, Key, Plain, Screen};

pub fn id<T: std::str::FromStr>(s: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    s.parse().unwrap()
}

pub fn ids() -> impl FnMut() -> CommandId + 'static {
    let mut n = 0;
    move || {
        n += 1;
        id(&format!("cmd-{n}"))
    }
}

pub fn session() -> SessionId {
    id("ses-1")
}

pub fn client() -> Client {
    Client::new(session(), ids())
}

pub fn cursor(sequence: u64) -> Cursor {
    Cursor {
        incarnation: id("inc-1"),
        sequence,
    }
}

pub fn welcome() -> HostFrame {
    HostFrame::Welcome(Welcome {
        schema: SCHEMA,
        actor: id("me"),
    })
}

pub fn attached(head: u64, next: Next) -> HostFrame {
    HostFrame::Attached(Attached {
        session: session(),
        attach: 1,
        incarnation: id("inc-1"),
        head,
        next,
    })
}

/// Each request gets the digest that belongs to it, however a test has changed it.
pub fn snapshot(sequence: u64, mut state: State) -> HostFrame {
    for request in &mut state.requests {
        request.digest = digest(&request.ask);
    }
    HostFrame::Snapshot(Snapshot {
        schema: SCHEMA,
        session: session(),
        attach: 1,
        cursor: cursor(sequence),
        event: id(&format!("e-{sequence}")),
        state,
    })
}

/// The same answer, to a later attach than the first.
pub fn on(attach: u64, mut frame: HostFrame) -> HostFrame {
    match &mut frame {
        HostFrame::Attached(attached) => attached.attach = attach,
        HostFrame::Snapshot(snapshot) => snapshot.attach = attach,
        other => panic!("answers no attach: {other:?}"),
    }
    frame
}

/// Everything that brings a new client to `state`.
pub fn join(state: State) -> Vec<HostFrame> {
    vec![welcome(), attached(20, Next::Snapshot), snapshot(20, state)]
}

pub fn result(command: &ClientFrame, outcome: Outcome) -> HostFrame {
    // Nothing is recorded about a refused command.
    let recorded = !matches!(outcome, Outcome::Refused { .. });
    HostFrame::Result(CommandResult {
        session: session(),
        command: sent(command).id.clone(),
        outcome,
        sequence: recorded.then_some(20),
    })
}

pub fn sent(frame: &ClientFrame) -> &Command {
    match frame {
        ClientFrame::Command(command) => command,
        other => panic!("not a command: {other:?}"),
    }
}

/// An event after `sequence`, for making gaps.
pub fn event(sequence: u64) -> HostFrame {
    HostFrame::Event(Event::new(
        session(),
        cursor(sequence),
        id(&format!("e-{sequence}")),
        0,
        &SessionRestarted {}.into(),
        true,
    ))
}

pub fn ready() -> State {
    let actor = |name: &str, label: &str| Actor {
        id: id(name),
        label: label.into(),
        can: vec![
            CommandKind::Submit,
            CommandKind::Decide,
            CommandKind::Interrupt,
        ],
        revoked: false,
        fence: id("e-admitted"),
    };
    State {
        actors: vec![actor("me", "Terminal"), actor("phone", "Phone")],
        run: Some(Run {
            id: 1,
            label: "Fake provider".into(),
            status: RunStatus::Ready,
            delayed: false,
            capabilities: [("interrupt".to_string(), Support::Supported)].into(),
            sandbox: None,
            approver: Some(Approver::User),
            provider: None,
            reason: None,
            exit_code: None,
            detail: None,
            directory: None,
            mode: Some(RunMode::Edits),
            continues: None,
        }),
        ..State::default()
    }
}

pub fn turn() -> Turn {
    Turn {
        id: id("turn-1"),
        run: 1,
        outcome: None,
        detail: None,
        interrupts: Vec::new(),
        usage: None,
    }
}

pub fn item(name: &str, sequence: u64, kind: ItemKind, text: &str) -> Item {
    Item {
        id: id(name),
        sequence,
        turn: Some(id("turn-1")),
        kind,
        text: text.into(),
        operation: None,
        outcome: Some(ItemOutcome::Completed),
        stopped_by: None,
        exit_code: None,
        resets_at: None,
        by: None,
        command: None,
        dispatch: None,
    }
}

pub fn said(name: &str, sequence: u64, text: &str) -> Item {
    item(name, sequence, ItemKind::AgentMessage, text)
}

pub fn command(line: &str) -> Operation {
    Operation::Command {
        command: line.into(),
        directory: Some("/work/demo".into()),
    }
}

pub fn option(name: &str, label: &str, effect: Effect, scope: Scope) -> ApprovalOption {
    ApprovalOption {
        id: id(name),
        label: label.into(),
        effect,
        scope,
        ends_turn: false,
    }
}

pub fn request(name: &str, sequence: u64, ask: Ask) -> Request {
    Request {
        id: id(name),
        revision: 1,
        sequence,
        turn: Some(id("turn-1")),
        item: None,
        digest: digest(&ask),
        ask,
        status: RequestStatus::Pending,
        decision: None,
        reason: None,
    }
}

pub fn approval_of(operation: Operation) -> Ask {
    Ask::Approval {
        operation,
        reason: Some("The command deletes files".into()),
        access: Some(Access::NoMarker),
        options: vec![
            option("once", "Allow once", Effect::Allow, Scope::Once),
            option("no", "Deny", Effect::Deny, Scope::Once),
        ],
    }
}

pub fn approval() -> Request {
    request("req-1", 7, approval_of(command("rm -r build")))
}

pub fn questions() -> Request {
    let question = |name: &str, prompt: &str, free_text: bool, multiple: bool| Question {
        id: name.into(),
        prompt: prompt.into(),
        options: vec!["main".into(), "release".into()],
        free_text,
        multiple,
        secret: false,
    };
    request(
        "req-2",
        12,
        Ask::Question {
            questions: vec![
                question("branch", "Which branch?", true, false),
                question("targets", "Which targets?", false, true),
            ],
        },
    )
}

/// The state while `approval()` waits.
pub fn waiting() -> State {
    let mut state = ready();
    state.turns = vec![turn()];
    let mut ask = item("m1", 5, ItemKind::UserMessage, "Clean the build directory.");
    ask.by = Some(id("me"));
    state.items = vec![ask, said("m2", 6, "I will remove it.")];
    state.requests = vec![approval()];
    state
}

pub fn decided(mut state: State, option: &str, by: &str, status: DispatchStatus) -> State {
    let request = &mut state.requests[0];
    request.status = RequestStatus::Decided;
    request.decision = Some(Decision {
        answer: Answer::Option { option: id(option) },
        by: id(by),
        command: id("cmd-other"),
        dispatch: Some(Dispatch {
            id: id("d-1"),
            status,
            detail: None,
        }),
    });
    state
}

/// As a view knows it that `zrig` opened on the session of a folder.
pub fn started() -> Here {
    Here {
        start_over: Some(("zrig stop".into(), "zrig".into())),
        ..Here::default()
    }
}

pub fn app(state: State, size: (u16, u16)) -> App {
    let mut app = App::new(client(), size).here(started());
    for frame in join(state) {
        app.receive(frame);
    }
    app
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
        draw(app, now);
        Self { now }
    }

    pub fn press(&mut self, app: &mut App, keys: &[Key]) -> Vec<ClientFrame> {
        let mut sent = Vec::new();
        for key in keys {
            self.now += Duration::from_secs(1);
            sent.extend(app.key(*key, self.now).send);
            draw(app, self.now);
        }
        sent
    }
}

/// Lays out a frame that is painted at once.
pub fn draw(app: &mut App, at: Instant) -> Screen {
    let screen = app.frame();
    app.painted(at);
    screen
}

/// Takes a frame in plain mode whose rows are written out at once.
pub fn print(
    printer: &mut Plain,
    frame: HostFrame,
    at: Instant,
) -> (Vec<String>, Vec<ClientFrame>) {
    let out = printer.receive(frame);
    printer.shown(at);
    out
}
