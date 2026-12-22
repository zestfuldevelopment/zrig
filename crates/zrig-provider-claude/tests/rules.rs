//! Cases a live run cannot produce on demand, built by hand.

use serde_json::{Value, json};
use zrig_provider::{
    Answer, ApprovalPosture, Body, Callback, CallbackReply, Capability, Checker, ChoiceId,
    Connection, Exit, Input, Level, OpId, OpenSession, Operation, Output, Provider, Rejection,
    Request, RequestClose, RequestId, RunId, Sandbox, SignIn, Support, TurnId,
};
use zrig_provider_claude::{ClaudeCode, TESTED_HOST, TESTED_VERSION, TOKEN_VARIABLE};

fn open(trusted: bool) -> OpenSession {
    OpenSession {
        cwd: "/work".into(),
        resume: None,
        approvals: ApprovalPosture::AskFirst,
        trusted_workspace: trusted,
    }
}

fn provider() -> ClaudeCode {
    ClaudeCode {
        host: TESTED_HOST.into(),
        ..ClaudeCode::default()
    }
}

struct Run {
    connection: Box<dyn Connection>,
    checker: Checker,
    events: Vec<Body>,
    replies: Vec<(u64, Option<Value>)>,
    writes: Vec<Value>,
    next_op: u32,
    next_callback: u64,
}

impl Run {
    /// A session that has had its first input, on a CLI of this version, with
    /// no sandbox set.
    fn start(version: &str) -> Self {
        Self::with_settings(version, Some(json!({})))
    }

    /// `opening` is the reply to the settings request made at start, if any.
    fn with_settings(version: &str, opening: Option<Value>) -> Self {
        let mut run = Self {
            connection: provider().connect(RunId(1), &open(false)),
            checker: Checker::default(),
            events: Vec::new(),
            replies: Vec::new(),
            writes: Vec::new(),
            next_op: 0,
            next_callback: 0,
        };
        let mut out = Vec::new();
        run.connection.start(&mut out);
        run.take(out);
        if let Some(settings) = opening {
            run.sandbox(settings);
        }
        run.submit("go");
        run.says(
            &json!({"type": "system", "subtype": "init", "session_id": "s",
            "claude_code_version": version, "permissionMode": "default"}),
        );
        run.says(
            &json!({"type": "user", "isReplay": true, "parent_tool_use_id": null,
            "message": {"content": [{"type": "text", "text": "go"}]}}),
        );
        run
    }

    fn take(&mut self, outputs: Vec<Output>) {
        for output in outputs {
            match output {
                Output::Write(bytes) => {
                    self.writes
                        .push(serde_json::from_slice(&bytes).expect("JSON"));
                }
                Output::CloseInput => self.writes.push(json!("closed")),
                Output::CallbackReply { id, reply } => {
                    let decision = match reply {
                        CallbackReply::Json(body) => {
                            let reply: Value = serde_json::from_slice(&body).unwrap_or_default();
                            let text = reply["result"]["content"][0]["text"].as_str();
                            text.and_then(|t| serde_json::from_str(t).ok())
                        }
                        CallbackReply::Accepted | CallbackReply::Refused => None,
                    };
                    self.replies.push((id, decision));
                }
                Output::Event(event) => {
                    self.checker.observe(&event).expect("event rules");
                    self.events.push(event.body);
                }
            }
        }
    }

    fn says(&mut self, message: &Value) {
        let mut out = Vec::new();
        let line = format!("{message}\n").into_bytes();
        self.connection.receive(Input::Stdout(line), &mut out);
        self.take(out);
    }

    fn operate(&mut self, operation: Operation) -> OpId {
        self.next_op += 1;
        let op = OpId(format!("op-{}", self.next_op));
        let mut out = Vec::new();
        self.checker.operated(&op).expect("new operation");
        self.connection.operate(op.clone(), operation, &mut out);
        self.take(out);
        op
    }

    fn submit(&mut self, text: &str) {
        self.operate(Operation::Submit { text: text.into() });
    }

    fn calls(&mut self, id: &str, input: &Value) {
        self.says(&json!({"type": "assistant", "parent_tool_use_id": null, "message": {
            "id": "m", "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": input}],
        }}));
    }

    /// A permission call, returning its callback ID.
    fn asks(&mut self, id: &str, input: &Value) -> u64 {
        self.next_callback += 1;
        let body = json!({"jsonrpc": "2.0", "id": self.next_callback, "method": "tools/call",
            "params": {"name": "approve", "arguments":
                {"tool_name": "Bash", "tool_use_id": id, "input": input}}});
        let mut out = Vec::new();
        let callback = self.next_callback;
        let body = body.to_string().into_bytes();
        self.connection
            .receive(Input::Callback { id: callback, body }, &mut out);
        self.take(out);
        callback
    }

    /// Answers the settings request just made.
    fn sandbox(&mut self, settings: Value) {
        let asked = self
            .writes
            .iter()
            .rev()
            .find(|w| w["request"]["subtype"] == "get_settings");
        let id = asked.expect("a settings request")["request_id"].clone();
        self.says(&json!({"type": "control_response", "response": {
            "subtype": "success", "request_id": id, "response": {"effective": settings}}}));
    }

    fn requests(&self) -> Vec<Request> {
        self.events
            .iter()
            .filter_map(|body| match body {
                Body::RequestOpened(request) => Some(request.clone()),
                _ => None,
            })
            .collect()
    }

    fn request(&mut self, id: &str, input: &Value) -> (u64, Request) {
        self.calls(id, input);
        let callback = self.asks(id, input);
        self.sandbox(json!({}));
        (callback, self.requests().pop().expect("a request"))
    }

    fn answer(&mut self, request: &RequestId, choice: &str) -> OpId {
        let request = request.clone();
        let answer = Answer::Choice(ChoiceId(choice.into()));
        self.operate(Operation::Answer { request, answer })
    }

    fn denied(&self, callback: u64) -> bool {
        self.replies.iter().any(|(id, body)| {
            *id == callback && body.as_ref().is_some_and(|b| b["behavior"] == "deny")
        })
    }

    fn allowed(&self) -> bool {
        self.replies
            .iter()
            .any(|(_, body)| body.as_ref().is_some_and(|b| b["behavior"] == "allow"))
    }

    fn rejected(&self, op: &OpId, reason: Rejection) -> bool {
        self.events.iter().any(|body| {
            matches!(body, Body::OpRejected { op: o, reason: r, .. } if o == op && *r == reason)
        })
    }
}

fn touch() -> Value {
    json!({"command": "touch x"})
}

#[test]
fn rig_prv_003_a_request_is_shown_only_once_its_call_is_in_the_stream() {
    let mut run = Run::start(TESTED_VERSION);
    let callback = run.asks("t1", &touch());
    run.sandbox(json!({}));
    assert_eq!(run.requests(), []);
    run.calls("t1", &touch());
    assert_eq!(run.requests().len(), 1);
    assert!(!run.denied(callback));
}

#[test]
fn rig_prv_003_forged_requests_are_refused() {
    // Different from the call it names.
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &touch());
    let other = run.asks("t1", &json!({"command": "ls"}));
    assert!(run.denied(other));
    assert_eq!(run.requests(), []);

    // A second one for the same call.
    let mut run = Run::start(TESTED_VERSION);
    let (first, _) = run.request("t1", &touch());
    let second = run.asks("t1", &touch());
    assert!(run.denied(second) && !run.denied(first));
    assert_eq!(run.requests().len(), 1);

    // For no call at all. It is refused when the turn ends.
    let mut run = Run::start(TESTED_VERSION);
    let callback = run.asks("nothing", &touch());
    run.sandbox(json!({}));
    run.says(&json!({"type": "result", "subtype": "success", "terminal_reason": "completed"}));
    assert!(run.denied(callback));
    assert_eq!(run.requests(), []);
}

fn declared(run: &Run) -> Option<Sandbox> {
    run.events.iter().find_map(|body| match body {
        Body::SessionReady { sandbox, .. } => Some(*sandbox),
        _ => None,
    })
}

fn warned(run: &Run, about: &str) -> bool {
    run.events.iter().any(|body| {
        matches!(body, Body::Notice { level: Level::Warning, message } if message.contains(about))
    })
}

#[test]
fn rig_prv_003_the_run_declares_its_sandbox() {
    let on = json!({"sandbox": {"enabled": true}});
    let off = json!({"sandbox": {"enabled": false}});
    for (version, settings, expected) in [
        (TESTED_VERSION, Some(json!({})), Sandbox::Inactive),
        (TESTED_VERSION, Some(off), Sandbox::Inactive),
        (TESTED_VERSION, Some(on), Sandbox::Active),
        // An unprobed version may mean something else by saying nothing.
        ("9.9.9", Some(json!({})), Sandbox::Unknown),
        // No settings in the reply.
        (TESTED_VERSION, Some(Value::Null), Sandbox::Unknown),
    ] {
        let run = Run::with_settings(version, settings);
        assert_eq!(declared(&run), Some(expected), "{version}");
    }
    // No reply by the end of the first turn.
    let mut run = Run::with_settings(TESTED_VERSION, None);
    assert_eq!(declared(&run), None);
    run.says(&json!({"type": "result", "subtype": "success", "terminal_reason": "completed"}));
    assert_eq!(declared(&run), Some(Sandbox::Unknown));
}

#[test]
fn rig_prv_003_expansion_follows_the_declared_and_current_sandbox() {
    let on = || json!({"sandbox": {"enabled": true}});
    let escape = || json!({"command": "touch x", "dangerouslyDisableSandbox": true});
    for (at_start, now, input, expected) in [
        (json!({}), json!({}), touch(), Some(false)),
        (on(), on(), touch(), None),
        (on(), on(), escape(), Some(true)),
        // Changed during the run. Never "no", and never "yes" against a run
        // declared to have no sandbox.
        (json!({}), on(), touch(), None),
        (json!({}), on(), escape(), None),
        (on(), json!({}), touch(), None),
    ] {
        let mut run = Run::with_settings(TESTED_VERSION, Some(at_start.clone()));
        run.calls("t1", &input);
        run.asks("t1", &input);
        assert_eq!(run.requests(), [], "shown before the settings were read");
        run.sandbox(now.clone());
        let request = run.requests().pop().expect("a request");
        assert_eq!(request.expands_access, expected, "{at_start} then {now}");
        assert_eq!(warned(&run, "during this run"), at_start != now);
    }
    let run = Run::start("9.9.9");
    assert!(warned(&run, "9.9.9"), "names the unprobed version");
}

#[test]
fn rig_prv_001_a_turns_usage_includes_its_subagents() {
    let result = |total: u64| {
        json!({
            "type": "result",
            "subtype": "success",
            "terminal_reason": "completed",
            // The turn without its subagents.
            "usage": {"input_tokens": 1, "cache_read_input_tokens": 2,
                      "cache_creation_input_tokens": 3, "output_tokens": 4},
            "modelUsage": {"m": {"inputTokens": total, "cacheReadInputTokens": total,
                                 "cacheCreationInputTokens": total, "outputTokens": total}},
        })
    };
    let mut run = Run::start(TESTED_VERSION);
    run.says(&result(10));
    run.submit("again");
    run.says(&result(25));
    let counted: Vec<_> = run
        .events
        .iter()
        .filter_map(|body| match body {
            Body::Usage {
                input_tokens,
                cached_input_tokens,
                output_tokens,
                ..
            } => Some((*input_tokens, *cached_input_tokens, *output_tokens)),
            _ => None,
        })
        .collect();
    assert_eq!(
        counted,
        [
            (Some(30), Some(10), Some(10)),
            (Some(45), Some(15), Some(15)),
        ]
    );
}

#[test]
fn rig_cmd_002_one_answer_and_no_decision_nobody_made() {
    let mut run = Run::start(TESTED_VERSION);
    let (_, request) = run.request("t1", &touch());
    let first = run.answer(&request.id, "allow");
    assert!(run.events.contains(&Body::OpSent { op: first }));
    let second = run.answer(&request.id, "allow");
    assert!(run.rejected(&second, Rejection::RequestNotPending));

    let mut run = Run::start(TESTED_VERSION);
    let (callback, request) = run.request("t1", &touch());
    let op = run.operate(Operation::Withdraw {
        request: request.id.clone(),
    });
    assert!(run.denied(callback) && run.events.contains(&Body::OpSent { op }));
    let late = run.answer(&request.id, "allow");
    assert!(run.rejected(&late, Rejection::RequestNotPending));
    assert!(!run.allowed());
}

#[test]
fn rig_cmd_003_after_an_interrupt_the_provider_withdraws() {
    let mut run = Run::start(TESTED_VERSION);
    let (callback, request) = run.request("t1", &touch());
    run.operate(Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    });
    assert!(!run.denied(callback), "nothing is sent for the person");
    let late = run.answer(&request.id, "allow");
    let withdrawn = run.operate(Operation::Withdraw {
        request: request.id.clone(),
    });
    assert!(run.rejected(&late, Rejection::RequestNotPending));
    assert!(run.rejected(&withdrawn, Rejection::RequestNotPending));
    assert!(!run.allowed());
}

#[test]
fn rig_prv_003_nothing_stays_answerable_after_shutdown_or_exit() {
    let mut run = Run::start(TESTED_VERSION);
    let (callback, request) = run.request("t1", &touch());
    run.calls("t2", &touch());
    let held = run.asks("t2", &touch());
    run.operate(Operation::Shutdown);
    // Refused before input closes.
    assert!(run.denied(callback) && run.denied(held));
    assert_eq!(run.writes.last(), Some(&json!("closed")));
    let late = run.answer(&request.id, "allow");
    assert!(run.rejected(&late, Rejection::NotReady));
    assert!(!run.allowed());

    let mut run = Run::start(TESTED_VERSION);
    let (_, request) = run.request("t1", &touch());
    let mut out = Vec::new();
    run.connection
        .receive(Input::Exited(Exit { code: None }), &mut out);
    run.take(out);
    assert!(run.events.contains(&Body::RequestClosed {
        request: request.id,
        close: RequestClose::RunEnded,
    }));
    assert!(matches!(run.events.last(), Some(Body::RunEnded { .. })));
}

#[test]
fn rig_plat_002_the_launch_is_explicit_and_keeps_the_token_out_of_arguments() {
    let callback = Callback {
        url: "http://127.0.0.1:1/mcp".into(),
        token: "secret-token".into(),
    };
    for trusted in [false, true] {
        let spec = provider()
            .launch(&open(trusted), Some(&callback))
            .expect("a command");
        let args: Vec<&str> = spec.args.iter().filter_map(|a| a.to_str()).collect();
        assert!(!args.iter().any(|a| a.contains("secret-token")));
        assert!(
            args.iter()
                .any(|a| a.contains(&format!("${{{TOKEN_VARIABLE}}}")))
        );
        assert_eq!(
            spec.set_env,
            [(TOKEN_VARIABLE.to_owned(), "secret-token".to_owned())]
        );
        assert!(!args.contains(&"--bare"));
        assert!(!args.iter().any(|a| a.contains("skip-permissions")));
        assert_eq!(args.contains(&"--strict-mcp-config"), !trusted);
        let sources = if trusted {
            "user,project,local"
        } else {
            "user"
        };
        assert!(args.windows(2).any(|w| w == ["--setting-sources", sources]));
        assert!(!spec.pass_env.iter().any(|name| name == "CLAUDECODE"));
    }
}

#[test]
fn rig_prv_001_sign_in_and_unprobed_versions() {
    let state = |body: &str| provider().sign_in_state(Exit { code: Some(0) }, body.as_bytes());
    assert_eq!(state(r#"{"loggedIn":true}"#), SignIn::SignedIn);
    assert_eq!(state(r#"{"loggedIn":false}"#), SignIn::SignedOut);
    assert_eq!(state("Please run /login"), SignIn::Unknown);

    let run = Run::start("9.9.9");
    let record = run.connection.capabilities();
    assert!(!record.is_probed());
    for capability in Capability::ALL {
        assert_eq!(record.support(capability), Support::Unknown);
    }
    let run = Run::start(TESTED_VERSION);
    assert!(run.connection.capabilities().is_probed());
    assert_eq!(provider().capabilities().unstated(), []);
}
