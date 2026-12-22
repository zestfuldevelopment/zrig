//! Cases a live run cannot produce on demand, built by hand.

use serde_json::{Value, json};
use zrig_provider::{
    Answer, Approval, ApprovalPosture, Ask, Body, Callback, CallbackReply, Capability, Checker,
    ChoiceId, Connection, Exit, Input, ItemEnd, Level, OpId, OpenSession, Operation, Output,
    Provider, ProviderSessionId, Rejection, Request, RequestClose, RequestId, RunId, Sandbox,
    SignIn, Subject, Support, TurnId,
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
        reads_settings: true,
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
        let mut run = Self::opened(provider(), None);
        if let Some(settings) = opening {
            run.sandbox(settings);
        }
        run.submit("go");
        run.init("s", version);
        run.says(
            &json!({"type": "user", "isReplay": true, "parent_tool_use_id": null,
            "message": {"content": [{"type": "text", "text": "go"}]}}),
        );
        run
    }

    fn opened(provider: ClaudeCode, resume: Option<&str>) -> Self {
        let mut open = open(false);
        open.resume = resume.map(|id| ProviderSessionId(id.into()));
        let mut run = Self {
            connection: provider.connect(RunId(1), &open),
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
        run
    }

    fn init(&mut self, session: &str, version: &str) {
        self.says(
            &json!({"type": "system", "subtype": "init", "session_id": session,
            "claude_code_version": version, "permissionMode": "default"}),
        );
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
        self.calls_tool(id, "Bash", input);
    }

    fn calls_tool(&mut self, id: &str, tool: &str, input: &Value) {
        self.says(&json!({"type": "assistant", "parent_tool_use_id": null, "message": {
            "id": "m", "content": [{"type": "tool_use", "id": id, "name": tool, "input": input}],
        }}));
    }

    /// A permission call, returning its callback ID.
    fn asks(&mut self, id: &str, input: &Value) -> u64 {
        self.asks_tool(id, "Bash", input)
    }

    fn asks_tool(&mut self, id: &str, tool: &str, input: &Value) -> u64 {
        self.next_callback += 1;
        let body = json!({"jsonrpc": "2.0", "id": self.next_callback, "method": "tools/call",
            "params": {"name": "approve", "arguments":
                {"tool_name": tool, "tool_use_id": id, "input": input}}});
        let mut out = Vec::new();
        let callback = self.next_callback;
        let body = body.to_string().into_bytes();
        self.connection
            .receive(Input::Callback { id: callback, body }, &mut out);
        self.take(out);
        callback
    }

    /// A whole approval: the call, the permission call and the settings reply.
    fn asked(&mut self, id: &str, input: &Value, settings: Value) -> Request {
        self.calls(id, input);
        self.asks(id, input);
        self.sandbox(settings);
        self.requests().pop().expect("a request")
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

fn approval(request: &Request) -> &Approval {
    request.approval().expect("an approval")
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
        assert_eq!(
            approval(&request).expands_access,
            expected,
            "{at_start} then {now}"
        );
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
        // Each documented sign-in route needs its variables.
        for name in [
            "ANTHROPIC_API_KEY",
            "AWS_REGION",
            "ANTHROPIC_VERTEX_PROJECT_ID",
            "ANTHROPIC_FOUNDRY_RESOURCE",
        ] {
            assert!(spec.pass_env.iter().any(|passed| passed == name), "{name}");
        }
    }
}

#[test]
fn rig_prv_001_sign_in_and_unprobed_versions() {
    let state = |code, body: &str| provider().sign_in_state(Exit { code }, body.as_bytes());
    assert_eq!(state(Some(0), "{}"), SignIn::SignedIn);
    assert_eq!(state(Some(1), "{}"), SignIn::SignedOut);
    // A crash, or a killed check, says nothing.
    assert_eq!(state(Some(1), "Please run /login"), SignIn::Unknown);
    assert_eq!(state(Some(0), ""), SignIn::Unknown);
    assert_eq!(state(None, "{}"), SignIn::Unknown);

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

#[test]
fn rig_prv_003_settings_are_not_read_unless_asked_for() {
    assert!(!ClaudeCode::default().reads_settings);
    let mut run = Run::opened(
        ClaudeCode {
            host: TESTED_HOST.into(),
            ..ClaudeCode::default()
        },
        None,
    );
    run.submit("go");
    run.init("s", TESTED_VERSION);
    assert_eq!(declared(&run), Some(Sandbox::Unknown));
    run.calls("t1", &touch());
    run.asks("t1", &touch());
    let request = run.requests().pop().expect("shown without waiting");
    assert_eq!(approval(&request).expands_access, None);
    let refused = approval(&request).may_expand_access();
    assert!(refused, "a host refuses it by default");
    assert!(run.writes.iter().all(|w| w["type"] != "control_request"));
}

#[test]
fn rig_prv_003_an_odd_sandbox_flag_is_not_read_as_off() {
    for settings in [
        json!({"sandbox": {"enabled": "true"}}),
        json!({"sandbox": {"enabled": 1}}),
        json!({"sandbox": "on"}),
    ] {
        let run = Run::with_settings(TESTED_VERSION, Some(settings.clone()));
        assert_eq!(declared(&run), Some(Sandbox::Unknown), "{settings}");
    }
}

fn result_of(id: &str, failed: bool) -> Value {
    json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [
        {"type": "tool_result", "tool_use_id": id, "is_error": failed, "content": "x"}]}})
}

fn ended(run: &Run) -> Vec<ItemEnd> {
    run.events
        .iter()
        .filter_map(|body| match body {
            Body::ItemEnded { end, .. } => Some(*end),
            _ => None,
        })
        .collect()
}

#[test]
fn rig_cmd_002_an_ended_call_or_turn_takes_no_answer() {
    // The call's result arrives before its request is withdrawn.
    let mut run = Run::start(TESTED_VERSION);
    let (callback, request) = run.request("t1", &touch());
    run.says(&result_of("t1", true));
    assert!(run.denied(callback));
    let late = run.answer(&request.id, "allow");
    assert!(run.rejected(&late, Rejection::RequestNotPending));

    // The turn ends before the permission call arrives.
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &touch());
    run.says(&json!({"type": "result", "subtype": "success", "terminal_reason": "completed"}));
    run.asks("t1", &touch());
    run.sandbox(json!({}));
    assert_eq!(run.requests(), []);
    assert!(!run.allowed());
}

#[test]
fn rig_cmd_003_nothing_is_opened_while_interrupted() {
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &touch());
    let held = run.asks("t1", &touch());
    run.operate(Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    });
    run.calls("t2", &touch());
    let later = run.asks("t2", &touch());
    assert!(run.denied(held) && run.denied(later));
    assert_eq!(run.requests(), []);
}

#[test]
fn rig_cmd_003_an_unusable_interrupt_reply_proves_nothing() {
    for (reply, unresolved) in [(json!({}), true), (json!({"subtype": "error"}), false)] {
        let mut run = Run::start(TESTED_VERSION);
        let (_, request) = run.request("t1", &touch());
        let op = run.operate(Operation::Interrupt {
            turn: TurnId("1-t1".into()),
        });
        let mut response = reply;
        response["request_id"] = run.writes.last().expect("sent")["request_id"].clone();
        run.says(&json!({"type": "control_response", "response": response}));
        assert_eq!(
            run.events.contains(&Body::OpUnresolved { op: op.clone() }),
            unresolved
        );
        assert_eq!(run.rejected(&op, Rejection::Provider), !unresolved);
        // Answers come back only when it is known not to have stopped.
        let answer = run.answer(&request.id, "allow");
        assert_eq!(
            run.rejected(&answer, Rejection::RequestNotPending),
            unresolved
        );
    }
}

#[test]
fn rig_prv_003_a_refused_call_that_succeeds_is_not_declined() {
    for (failed, expected) in [(true, ItemEnd::Declined), (false, ItemEnd::Completed)] {
        let mut run = Run::start(TESTED_VERSION);
        let (_, request) = run.request("t1", &touch());
        run.answer(&request.id, "deny");
        run.says(&result_of("t1", failed));
        assert_eq!(ended(&run), [expected]);
    }
}

#[test]
fn rig_prv_003_another_session_is_stopped_and_not_called_resumed() {
    let mut run = Run::opened(provider(), Some("wanted"));
    run.sandbox(json!({}));
    run.submit("go");
    run.init("other", TESTED_VERSION);
    assert!(
        run.events
            .iter()
            .any(|body| matches!(body, Body::SessionReady { resumed: false, .. }))
    );
    let sent: Vec<_> = run.writes.iter().rev().take(2).collect();
    assert_eq!(sent[0], &json!("closed"));
    assert_eq!(sent[1]["request"]["subtype"], "interrupt");
    let more = run.operate(Operation::Submit {
        text: "more".into(),
    });
    assert!(run.rejected(&more, Rejection::NotReady));
}

#[test]
fn rig_prv_003_nothing_being_approved_is_left_out() {
    let mut run = Run::start(TESTED_VERSION);
    let input = json!({"command": "make", "description": "Build", "timeout": 600000});
    let (_, request) = run.request("t1", &input);
    assert_eq!(
        request.reason.as_deref(),
        Some("Build\nTime limit: 600000 ms")
    );

    let mut run = Run::start(TESTED_VERSION);
    let input = json!({"questions": [{"question": "Which?", "options": [
        {"label": "A", "description": "also deletes the cache", "preview": "rm -r cache"}]}]});
    let tool = "AskUserQuestion";
    run.calls_tool("q", tool, &input);
    run.asks_tool("q", tool, &input);
    run.sandbox(json!({}));
    let request = run.requests().pop().expect("a question");
    let Ask::Question { fields } = &request.ask else {
        panic!("not a question: {:?}", request.ask);
    };
    assert_eq!(
        fields[0].prompt,
        "Which?\nA: also deletes the cache\nA: rm -r cache"
    );
}

#[test]
fn rig_prv_003_a_question_with_unknown_parts_is_shown_whole() {
    let tool = "AskUserQuestion";
    let option = json!({"label": "A"});
    for input in [
        json!({"questions": [{"question": "Q?", "options": [option]}], "also": "x"}),
        json!({"questions": [{"question": "Q?", "options": [option], "also": "x"}]}),
        json!({"questions": [{"question": "Q?", "options": [{"label": "A", "also": "x"}]}]}),
    ] {
        let mut run = Run::start(TESTED_VERSION);
        run.calls_tool("q", tool, &input);
        run.asks_tool("q", tool, &input);
        run.sandbox(json!({}));
        let request = run.requests().pop().expect("a request");
        let Subject::OtherTool { input: shown, .. } = &approval(&request).subject else {
            panic!("shown in part: {:?}", request.ask);
        };
        assert_eq!(serde_json::from_str::<Value>(shown).expect("JSON"), input);
    }
}

#[test]
fn rig_prv_003_nothing_is_written_after_input_closes() {
    // Shut down before Claude Code has said anything.
    let mut run = Run::opened(provider(), None);
    run.operate(Operation::Shutdown);
    let written = run.writes.clone();
    assert_eq!(written.last(), Some(&json!("closed")));
    run.sandbox(json!({}));
    run.init("s", TESTED_VERSION);
    run.calls("t1", &touch());
    let held = run.asks("t1", &touch());
    let mut out = Vec::new();
    run.connection.start(&mut out);
    run.take(out);
    assert!(run.denied(held));
    assert_eq!(run.writes, written);
}

#[test]
fn rig_cmd_002_a_question_offers_no_choice_and_can_be_withdrawn() {
    let tool = "AskUserQuestion";
    let input = json!({"questions": [{"question": "Q?", "options": [{"label": "A"}]}]});
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("q", tool, &input);
    let held = run.asks_tool("q", tool, &input);
    run.sandbox(json!({}));
    let request = run.requests().pop().expect("a question");
    assert!(request.approval().is_none(), "a question grants nothing");
    for choice in ["allow", "deny"] {
        run.answer(&request.id, choice);
    }
    assert!(!run.denied(held), "a choice it never offered was taken");
    run.operate(Operation::Withdraw {
        request: request.id,
    });
    assert!(run.denied(held));
}

#[test]
fn rig_prv_003_after_a_change_access_stays_unknown() {
    let mut run = Run::start(TESTED_VERSION);
    let first = run.asked("t1", &touch(), json!({}));
    assert_eq!(approval(&first).expands_access, Some(false));
    let held = run.next_callback;
    let second = run.asked("t2", &touch(), json!({"sandbox": {"enabled": true}}));
    assert_eq!(approval(&second).expands_access, None);
    assert!(run.denied(held), "the earlier approval stayed open");
    // Changing back proves nothing about what happened in between.
    let third = run.asked("t3", &touch(), json!({}));
    assert_eq!(approval(&third).expands_access, None);
}
