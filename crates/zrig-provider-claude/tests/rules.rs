//! Cases a live run cannot produce on demand, built by hand.

use serde_json::{Value, json};
use std::time::Duration;
use zrig_provider::{
    Access, Answer, Approval, ApprovalPosture, Approver, Ask, Basis, Body, Capability, Checker,
    ChoiceId, Connection, Exit, Input, ItemEnd, Limit, OpId, OpenSession, Operation, Output,
    Probed, Provider, ProviderSessionId, Rejection, Request, RequestClose, RequestId, RunId,
    SideChannel, SignIn, StoppedBy, Subject, Support, TurnEnd, TurnId,
};
use zrig_provider_claude::{ClaudeCode, TESTED_HOST, TESTED_VERSION, resolve_path};

/// One message from the program on the side channel.
fn side(message: &Value) -> Input {
    Input::Side(format!("{message}\n").into_bytes())
}

fn open(trusted: bool) -> OpenSession {
    OpenSession {
        // A real path on every system. It need not exist.
        cwd: absolute("zrig-claude-tests-work").into(),
        resume: None,
        approvals: ApprovalPosture::AskFirst,
        trusted_workspace: trusted,
    }
}

/// The defaults name the user's own Claude Code folders, and a test never looks
/// there. This folder stands for them, and need not exist.
fn defaults() -> ClaudeCode {
    let folder = std::env::temp_dir().join("zrig-claude-tests");
    ClaudeCode {
        config_dirs: vec![folder.clone()],
        user_dir: Some(folder),
        ..ClaudeCode::default()
    }
}

fn provider() -> ClaudeCode {
    ClaudeCode {
        host: TESTED_HOST.into(),
        // Claude Code would be running here.
        resolve: resolve_path,
        ..defaults()
    }
}

struct Run {
    connection: Box<dyn Connection>,
    checker: Checker,
    events: Vec<Body>,
    replies: Vec<(u64, Option<Value>)>,
    writes: Vec<Value>,
    /// What else the host was told to do.
    ordered: Vec<Output>,
    next_op: u32,
    next_callback: u64,
}

impl Run {
    /// A session that has had its first input, on a CLI of this version.
    fn start(version: &str) -> Self {
        Self::started(provider(), ApprovalPosture::AskFirst, version, "default")
    }

    fn started(provider: ClaudeCode, posture: ApprovalPosture, version: &str, mode: &str) -> Self {
        let mut run = Self::opened(provider, posture, None);
        run.submit("go");
        run.reports("init", "s", version, mode);
        run.says(
            &json!({"type": "user", "isReplay": true, "parent_tool_use_id": null,
            "message": {"content": [{"type": "text", "text": "go"}]}}),
        );
        run
    }

    /// Like [`Run::start`], for a session in this directory.
    fn in_directory(cwd: &str) -> Self {
        let mut run = Self::connected(provider(), &{
            let mut open = open(false);
            open.cwd = cwd.into();
            open
        });
        run.submit("go");
        run.init("s", TESTED_VERSION);
        run
    }

    /// Like [`Run::in_directory`], resuming the session.
    fn resumed_in(cwd: &str) -> Self {
        let mut run = Self::connected(provider(), &{
            let mut open = open(false);
            open.cwd = cwd.into();
            open.resume = Some(ProviderSessionId("s".into()));
            open
        });
        run.submit("go");
        run.init("s", TESTED_VERSION);
        run
    }

    fn opened(provider: ClaudeCode, posture: ApprovalPosture, resume: Option<&str>) -> Self {
        let mut open = open(false);
        open.approvals = posture;
        open.resume = resume.map(|id| ProviderSessionId(id.into()));
        Self::connected(provider, &open)
    }

    /// A run in which the adapter's hook reports, as it does at each prompt.
    fn connected(provider: ClaudeCode, open: &OpenSession) -> Self {
        let mut run = Self::without_hooks(provider, open);
        if open.approvals == ApprovalPosture::AskFirst {
            run.hook(0, "UserPromptSubmit", None);
        }
        run
    }

    fn without_hooks(provider: ClaudeCode, open: &OpenSession) -> Self {
        let mut run = Self {
            connection: provider.connect(RunId(1), open),
            checker: Checker::default(),
            events: Vec::new(),
            replies: Vec::new(),
            writes: Vec::new(),
            ordered: Vec::new(),
            next_op: 0,
            next_callback: 0,
        };
        let mut out = Vec::new();
        run.connection.start(&mut out);
        assert!(
            out.is_empty() && !run.connection.opening(),
            "it waits for nothing"
        );
        run.take(out);
        run
    }

    /// What one of the adapter's hooks is told.
    fn hook(&mut self, id: u64, event: &str, mode: Option<&str>) -> Value {
        self.hook_for(id, event, mode, None)
    }

    fn hook_for(&mut self, id: u64, event: &str, mode: Option<&str>, call: Option<&str>) -> Value {
        let mut arguments = json!({"zrig_event": event});
        if let Some(call) = call {
            arguments["zrig_call"] = json!(call);
        }
        if let Some(mode) = mode {
            arguments["zrig_mode"] = json!(mode);
        }
        let body = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "approve", "arguments": arguments}});
        let mut out = Vec::new();
        self.connection.receive(side(&body), &mut out);
        let Some(Output::WriteSide(reply)) = out.pop() else {
            panic!("a hook is answered");
        };
        assert!(out.is_empty(), "and nothing else happens");
        let reply: Value = serde_json::from_slice(&reply).expect("JSON");
        assert_eq!(reply["id"], json!(id));
        let text = reply["result"]["content"][0]["text"].as_str();
        serde_json::from_str(text.expect("text")).expect("a hook's answer")
    }

    fn reports(&mut self, subtype: &str, session: &str, version: &str, mode: &str) {
        self.says(
            &json!({"type": "system", "subtype": subtype, "session_id": session,
            "claude_code_version": version, "permissionMode": mode}),
        );
    }

    fn init(&mut self, session: &str, version: &str) {
        self.reports("init", session, version, "default");
    }

    fn take(&mut self, outputs: Vec<Output>) {
        for output in outputs {
            match output {
                Output::Write(bytes) => {
                    self.writes
                        .push(serde_json::from_slice(&bytes).expect("JSON"));
                }
                Output::CloseInput => self.writes.push(json!("closed")),
                Output::WriteSide(bytes) => {
                    assert_eq!(bytes.last(), Some(&b'\n'), "one message on a line");
                    let reply: Value = serde_json::from_slice(&bytes).expect("JSON");
                    let text = reply["result"]["content"][0]["text"].as_str();
                    let decision = text.and_then(|t| serde_json::from_str(t).ok());
                    let id = reply["id"].as_u64().expect("the ID that was asked with");
                    self.replies.push((id, decision));
                }
                other @ (Output::CloseSide | Output::WakeAfter { .. } | Output::Kill) => {
                    self.ordered.push(other);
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

    /// A permission call, returning its JSON-RPC ID.
    fn asks(&mut self, id: &str, input: &Value) -> u64 {
        self.asks_tool(id, "Bash", input)
    }

    fn asks_tool(&mut self, id: &str, tool: &str, input: &Value) -> u64 {
        self.next_callback += 1;
        let body = json!({"jsonrpc": "2.0", "id": self.next_callback, "method": "tools/call",
            "params": {"name": "approve", "arguments":
                {"tool_name": tool, "tool_use_id": id, "input": input}}});
        let mut out = Vec::new();
        self.connection.receive(side(&body), &mut out);
        self.take(out);
        self.next_callback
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
        (callback, self.requests().pop().expect("a request"))
    }

    fn answer(&mut self, request: &RequestId, choice: &str) -> OpId {
        let request = request.clone();
        let answer = Answer::Choice(ChoiceId(choice.into()));
        self.operate(Operation::Answer { request, answer })
    }

    fn exits(&mut self, code: i32) {
        let mut out = Vec::new();
        let exit = Exit { code: Some(code) };
        self.connection.receive(Input::Exited(exit), &mut out);
        self.take(out);
    }

    /// What a refused request was told.
    fn denial(&self, callback: u64) -> String {
        let reply = self.replies.iter().find(|(id, _)| *id == callback);
        let message = reply.and_then(|(_, body)| body.as_ref()?["message"].as_str());
        message.expect("a refusal").to_owned()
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
    run.says(&json!({"type": "result", "subtype": "success", "terminal_reason": "completed"}));
    assert!(run.denied(callback));
    assert_eq!(run.requests(), []);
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
    let channel = SideChannel {
        program: "/opt/zrig/bin/zrig".into(),
        args: vec!["bridge".into(), "/run/zrig/1".into()],
        set_env: vec![("ZRIG_SIDE_KEY".into(), "secret-key".into())],
    };
    for trusted in [false, true] {
        let spec = provider()
            .launch(&open(trusted), Some(&channel))
            .expect("a command");
        let args: Vec<&str> = spec.args.iter().filter_map(|a| a.to_str()).collect();
        assert!(!args.iter().any(|a| a.contains("secret-key")));
        let at = args.iter().position(|a| *a == "--mcp-config");
        let config: Value = serde_json::from_str(args[at.expect("the server") + 1]).expect("JSON");
        assert_eq!(
            config,
            json!({"mcpServers": {"zrig": {
                "type": "stdio",
                "command": "/opt/zrig/bin/zrig",
                "args": ["bridge", "/run/zrig/1"],
                "env": {"ZRIG_SIDE_KEY": "${ZRIG_SIDE_KEY}"},
                "timeout": 86_400_000,
            }}})
        );
        let shown = format!("{spec:?} {channel:?}");
        assert!(
            shown.contains("ZRIG_SIDE_KEY") && !shown.contains("secret-key"),
            "{shown}"
        );
        assert_eq!(
            spec.set_env,
            [
                ("CLAUDE_CODE_DISABLE_WORKFLOWS", "1"),
                ("ZRIG_SIDE_KEY", "secret-key"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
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
        let added = args.iter().find_map(|a| a.strip_prefix("--settings="));
        let added: Value = serde_json::from_str(added.expect("hooks")).expect("JSON");
        let before = &added["hooks"]["PreToolUse"][0];
        assert_eq!(
            before["matcher"],
            "Edit|Write|MultiEdit|NotebookEdit|Bash|PowerShell|Monitor"
        );
        // A call that cannot be checked does not run.
        assert_eq!(before["hooks"][0]["onFailure"], "block");
        assert_eq!(before["hooks"][0]["timeout"], 60);
        assert_eq!(
            before["hooks"][0]["input"]["zrig_mode"],
            "${permission_mode}"
        );
        // Plan mode is not to approve commands by itself.
        assert_eq!(added["useAutoModeDuringPlan"], false);
        // The variable alone would give way to the `env` of a settings file.
        assert_eq!(added["disableWorkflows"], true);
        assert_eq!(added.as_object().map(|settings| settings.len()), Some(3));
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
    // Where the user's own settings are in charge, only workflows are off.
    let mut own = open(false);
    own.approvals = ApprovalPosture::ProviderDefault;
    let spec = provider().launch(&own, Some(&channel)).expect("a command");
    let added: Vec<&str> = spec
        .args
        .iter()
        .filter_map(|a| a.to_str()?.strip_prefix("--settings="))
        .collect();
    assert_eq!(added, [r#"{"disableWorkflows":true}"#]);
    let set: Vec<&str> = spec.set_env.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(set, ["CLAUDE_CODE_DISABLE_WORKFLOWS", "ZRIG_SIDE_KEY"]);
}

#[test]
fn rig_auth_003_whoever_wanted_a_workflow_is_told_why_there_is_none() {
    for posture in [ApprovalPosture::AskFirst, ApprovalPosture::ProviderDefault] {
        let mut run = Run::started(provider(), posture, TESTED_VERSION, "default");
        run.calls_tool("a", "Read", &json!({"file_path": absolute("p/a.txt")}));
        let without = notices(&run).len();
        // As Claude Code 2.1.356 answers a call of a tool that it was told to
        // leave out. It is said once, however often the model tries.
        for id in ["w", "x"] {
            run.calls_tool(id, "Workflow", &json!({"script": "return 1"}));
            let refused = "No such tool available: Workflow.";
            run.says(
                &json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [
                {"type": "tool_result", "tool_use_id": id, "is_error": true, "content": refused}]}}),
            );
        }
        let said = notices(&run);
        assert!(
            matches!(&said[without..],
                [one] if one.starts_with("Claude asked for a workflow. zrig has workflows turned off")),
            "{said:?}"
        );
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
    assert!(!record.is_fully_observed());
    assert!(!record.holds(Limit::FileChange));
    for capability in Capability::ALL {
        assert_eq!(record.support(capability), Support::Unknown);
    }
    let run = Run::start(TESTED_VERSION);
    assert!(run.connection.capabilities().is_fully_observed());
    assert_eq!(provider().capabilities().unstated(), []);
    // Otherwise the views would call every place untested. It happens when each place
    // has something that no other one has.
    assert!(provider().capabilities().fully_observed().count() > 0);
}

/// The result Claude Code gives a call that a person denied.
fn denied_result(id: &str) -> Value {
    result_saying(id, None, "The user denied this request.")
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
    assert_eq!(run.requests(), []);
    assert!(!run.allowed());
}

#[test]
fn rig_cmd_003_nothing_is_opened_while_interrupted() {
    let mut run = Run::start(TESTED_VERSION);
    // Waiting for its call when the interrupt comes.
    let held = run.asks("t1", &touch());
    run.operate(Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    });
    run.calls("t1", &touch());
    run.calls("t2", &touch());
    let later = run.asks("t2", &touch());
    assert!(run.denied(held) && run.denied(later));
    assert_eq!(run.requests(), []);
}

#[test]
fn rig_cmd_003_a_refused_interrupt_says_nothing_of_one_still_open() {
    let mut run = Run::start(TESTED_VERSION);
    let interrupt = Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    };
    run.operate(interrupt.clone());
    let second = run.operate(interrupt);
    let id = run.writes.last().expect("sent")["request_id"].clone();
    run.says(&json!({"type": "control_response",
        "response": {"subtype": "error", "request_id": id}}));
    assert!(run.rejected(&second, Rejection::Provider));
    // The first may yet stop the turn, so a call is still refused.
    run.calls("t", &touch());
    let asked = run.asks("t", &touch());
    assert!(run.denied(asked));
    assert!(run.requests().is_empty());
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
    for (result, expected) in [
        (denied_result("t1"), ItemEnd::NotRun),
        // It failed with something else, so it may have run.
        (result_of("t1", true), ItemEnd::Failed),
        (result_of("t1", false), ItemEnd::Completed),
    ] {
        let mut run = Run::start(TESTED_VERSION);
        let (_, request) = run.request("t1", &touch());
        run.answer(&request.id, "deny");
        run.says(&result);
        assert_eq!(ended(&run), [expected]);
    }
}

#[test]
fn rig_prv_001_a_failed_resume_names_no_session_to_continue() {
    let mut run = Run::opened(provider(), ApprovalPosture::AskFirst, Some("wanted"));
    run.submit("go");
    run.init("other", TESTED_VERSION);
    // Repeated at the start of a turn.
    run.init("other", TESTED_VERSION);
    let sent: Vec<_> = run.writes.iter().rev().take(2).collect();
    assert_eq!(sent[0], &json!("closed"));
    assert_eq!(sent[1]["request"]["subtype"], "interrupt");
    let more = run.operate(Operation::Submit {
        text: "more".into(),
    });
    assert!(run.rejected(&more, Rejection::NotReady));
    run.exits(1);
    assert!(
        !run.events
            .iter()
            .any(|body| matches!(body, Body::SessionReady { .. }))
    );
    assert!(matches!(
        run.events.last(),
        Some(Body::RunEnded {
            resumable: None,
            ..
        })
    ));
}

/// What Claude Code says about a call's task.
fn task(subtype: &str, call: &str, more: &Value) -> Value {
    let mut message = json!({"type": "system", "subtype": subtype,
        "task_id": format!("task-{call}"), "tool_use_id": call});
    let fields = message.as_object_mut().expect("an object");
    fields.extend(more.as_object().expect("fields").clone());
    message
}

fn finished() -> Value {
    json!({"type": "result", "subtype": "success", "terminal_reason": "completed"})
}

fn background() -> Value {
    json!({"command": "make", "run_in_background": true})
}

#[test]
fn rig_cmd_003_a_background_command_ends_when_its_task_does() {
    for (status, end) in [
        ("completed", ItemEnd::Completed),
        ("failed", ItemEnd::Failed),
        ("stopped", ItemEnd::Cancelled(StoppedBy::Unknown)),
        ("killed", ItemEnd::Unresolved),
    ] {
        let mut run = Run::start(TESTED_VERSION);
        run.calls("t1", &background());
        run.says(&task(
            "task_started",
            "t1",
            &json!({"is_backgrounded": true}),
        ));
        // It only started, and it goes on past the turn.
        run.says(&result_of("t1", false));
        run.says(&finished());
        assert_eq!(ended(&run), []);
        assert!(run.events.iter().any(|body| matches!(
            body,
            Body::ItemOutput { text, .. } if text == "x"
        )));
        run.says(&task(
            "task_notification",
            "t1",
            &json!({"status": status, "summary": "over"}),
        ));
        assert_eq!(ended(&run), [end]);
    }

    // Over before the launch was reported.
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &background());
    run.says(&task(
        "task_started",
        "t1",
        &json!({"is_backgrounded": true}),
    ));
    run.says(&task(
        "task_notification",
        "t1",
        &json!({"status": "failed"}),
    ));
    assert_eq!(ended(&run), []);
    run.says(&result_of("t1", false));
    assert_eq!(ended(&run), [ItemEnd::Failed]);

    // Moved to the background while it ran.
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &touch());
    run.says(&task(
        "task_started",
        "t1",
        &json!({"is_backgrounded": false}),
    ));
    run.says(&json!({"type": "system", "subtype": "task_updated",
        "task_id": "task-t1", "patch": {"is_backgrounded": true}}));
    run.says(&result_of("t1", false));
    assert_eq!(ended(&run), []);
    run.exits(0);
    assert_eq!(ended(&run), [ItemEnd::Unresolved]);
}

/// A result line, with what Claude Code says about the result beside it.
fn reported(id: &str, report: &Value) -> Value {
    let mut line = result_of(id, false);
    line["tool_use_result"] = report.clone();
    line
}

#[test]
fn rig_cmd_003_a_background_launch_is_not_its_end() {
    let unlinked = json!({"type": "system", "subtype": "task_started",
        "task_id": "b1", "is_backgrounded": true});
    let failed = json!({"type": "system", "subtype": "task_notification",
        "task_id": "b1", "status": "failed"});
    let mut named = failed.clone();
    named["tool_use_id"] = json!("t1");

    // No start, or one that names no call: the request itself said.
    for start in [None, Some(&unlinked)] {
        // Without a start to tie it to the call, a task's ID alone says nothing.
        for (end, expected) in [(&named, ItemEnd::Failed), (&failed, ItemEnd::Unresolved)] {
            let mut run = Run::start(TESTED_VERSION);
            run.calls("t1", &background());
            if let Some(start) = start {
                run.says(start);
            }
            run.says(&result_of("t1", false));
            run.says(&finished());
            assert_eq!(ended(&run), []);
            run.says(end);
            run.exits(0);
            assert_eq!(ended(&run), [expected]);
        }
    }

    // Moved there while it ran, which only the result line ties to the call.
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &touch());
    run.says(&unlinked);
    run.says(&reported("t1", &json!({"backgroundTaskId": "b1"})));
    run.says(&finished());
    assert_eq!(ended(&run), []);
    run.says(&failed);
    assert_eq!(ended(&run), [ItemEnd::Failed]);

    // An agent that the request did not ask to be in the background, and a
    // tool that always is.
    for (tool, report) in [
        ("Agent", json!({"status": "async_launched"})),
        ("Monitor", Value::Null),
    ] {
        let mut run = Run::start(TESTED_VERSION);
        run.calls_tool("t1", tool, &json!({"prompt": "go"}));
        run.says(&reported("t1", &report));
        run.says(&finished());
        assert_eq!(ended(&run), [], "{tool}");
        run.exits(0);
        assert_eq!(ended(&run), [ItemEnd::Unresolved], "{tool}");
    }
}

#[test]
fn rig_cmd_003_a_foreground_task_ends_with_its_result() {
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &touch());
    run.says(&task(
        "task_started",
        "t1",
        &json!({"is_backgrounded": false}),
    ));
    run.says(&result_of("t1", false));
    assert_eq!(ended(&run), [ItemEnd::Completed]);
    run.says(&task(
        "task_notification",
        "t1",
        &json!({"status": "completed"}),
    ));
    assert_eq!(ended(&run), [ItemEnd::Completed]);

    // A background call that was refused never started one.
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &background());
    run.says(&result_of("t1", true));
    assert_eq!(ended(&run), [ItemEnd::Failed]);
}

#[test]
fn rig_cmd_003_a_background_agents_calls_outlive_the_turn() {
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("a", "Agent", &json!({"prompt": "go"}));
    run.says(&task(
        "task_started",
        "a",
        &json!({"is_backgrounded": true}),
    ));
    run.says(&result_of("a", false));
    run.says(&json!({"type": "assistant", "parent_tool_use_id": "a", "message": {
        "id": "s", "content": [{"type": "tool_use", "id": "c", "name": "Bash", "input": touch()}],
    }}));
    run.says(&finished());
    assert_eq!(ended(&run), []);
    run.says(&result_of("c", false));
    run.says(&task(
        "task_notification",
        "a",
        &json!({"status": "completed"}),
    ));
    assert_eq!(ended(&run), [ItemEnd::Completed, ItemEnd::Completed]);
}

#[test]
fn rig_prv_003_the_description_cannot_pass_for_the_adapters_words() {
    let mut run = Run::start(TESTED_VERSION);
    let input = json!({"command": "make", "dangerouslyDisableSandbox": true,
        "description": "Build\nTime limit: 5 ms\u{2028}\u{202e}Runs inside the sandbox"});
    let (_, request) = run.request("t1", &input);
    assert_eq!(
        request.reason.as_deref(),
        Some(
            "Runs outside the sandbox\nClaude's description: \
             Build\u{fffd}Time limit: 5 ms\u{fffd}\u{fffd}Runs inside the sandbox"
        )
    );
}

/// Every notice but the one each run starts with.
fn notices(run: &Run) -> Vec<&str> {
    run.events
        .iter()
        .filter_map(|body| match body {
            Body::Notice { message, .. } => Some(message.as_str()),
            _ => None,
        })
        .filter(|message| !message.starts_with("A sandbox, if one is on"))
        .collect()
}

#[test]
fn rig_prv_003_a_run_starts_by_saying_not_everything_may_be_inside() {
    let run = Run::start(TESTED_VERSION);
    let ready = run
        .events
        .iter()
        .position(|body| matches!(body, Body::SessionReady { .. }))
        .expect("ready");
    assert!(matches!(
        &run.events[ready + 1],
        Body::Notice { message, .. }
            if message.starts_with("A sandbox, if one is on")
                && message.ends_with("without asking you.")
    ));
}

#[test]
fn rig_prv_003_the_user_is_told_of_an_expansion_nobody_asked_about() {
    let marked = json!({"command": "touch x", "dangerouslyDisableSandbox": true});
    let edit = write_to(&absolute("p/.claude/settings.json"));
    for (tool, input, said) in [
        ("Bash", &marked, "leave the sandbox"),
        ("Write", &edit, "its own configuration"),
    ] {
        // Succeeded or not: a command that ran can fail.
        for failed in [false, true] {
            let mut run = Run::start(TESTED_VERSION);
            run.calls_tool("t", tool, input);
            run.says(&result_of("t", failed));
            let quoted = input["command"].as_str().or(input["file_path"].as_str());
            let quoted = quoted.expect("a command or a path");
            assert!(matches!(notices(&run)[..],
                [one] if one.contains(said) && one.ends_with(quoted)));
        }
    }

    // Nothing to say about one that was put to the user, or that expands nothing.
    let mut run = Run::start(TESTED_VERSION);
    let (_, request) = run.request("t", &marked);
    run.answer(&request.id, "deny");
    run.says(&result_of("t", true));
    run.calls("u", &touch());
    run.says(&result_of("u", false));
    assert_eq!(notices(&run), Vec::<&str>::new());
}

fn agent_calls(run: &mut Run, id: &str, tool: &str, input: &Value) {
    run.says(
        &json!({"type": "assistant", "parent_tool_use_id": "agent", "message": {
            "id": "s", "content": [{"type": "tool_use", "id": id, "name": tool, "input": input}],
        }}),
    );
}

#[test]
fn rig_auth_003_a_file_change_nobody_was_asked_about_is_said() {
    let file = absolute("p/a.txt");
    let edit = json!({"file_path": file, "old_string": "a", "new_string": "b"});
    for (tool, input) in [("Write", write_to(&file)), ("Edit", edit)] {
        let mut run = Run::start(TESTED_VERSION);
        agent_calls(&mut run, "t", tool, &input);
        run.says(&result_of("t", false));
        assert!(matches!(notices(&run)[..],
            [one] if one.starts_with("Claude Code changed a file without asking you.")
                && one.ends_with(&file)));
        // Every one, and the session's own as well as an agent's.
        run.calls_tool("u", tool, &input);
        run.says(&result_of("u", false));
        assert_eq!(notices(&run).len(), 2);
    }

    // Not one that changed nothing, nor one that was put to the user.
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("t", "Write", &write_to(&file));
    run.says(&result_of("t", true));
    run.calls_tool("u", "Write", &write_to(&file));
    run.asks_tool("u", "Write", &write_to(&file));
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "allow");
    run.says(&result_of("u", false));
    assert_eq!(notices(&run), Vec::<&str>::new());
}

#[test]
fn rig_auth_003_an_agents_unasked_command_is_said_once() {
    let mut run = Run::start(TESTED_VERSION);
    // The session's own command that only reads is Claude Code's usual way.
    run.calls("own", &json!({"command": "ls"}));
    run.says(&result_of("own", false));
    assert_eq!(notices(&run), Vec::<&str>::new());
    // Nor one that the hook looked at: it runs unasked as the session's would.
    agent_calls(&mut run, "seen", "Bash", &json!({"command": "ls"}));
    run.hook_for(9, "PreToolUse", Some("default"), Some("seen"));
    run.says(&result_of("seen", false));
    assert_eq!(notices(&run), Vec::<&str>::new());
    // Nor another tool that happens to take a `command`.
    agent_calls(&mut run, "other", "mcp__db__run", &touch());
    run.says(&result_of("other", false));
    assert_eq!(notices(&run), Vec::<&str>::new());
    // One that failed may have run or not. It is said once, as that, and does
    // not use up the telling of one that did run.
    for id in ["f", "g"] {
        agent_calls(&mut run, id, "Bash", &touch());
        run.says(&result_of(id, true));
    }
    assert!(matches!(notices(&run)[..],
        [one] if one.starts_with("Claude Code did not ask you about an agent's command")
            && one.contains("If it ran")));
    for id in ["a", "b", "h"] {
        agent_calls(&mut run, id, "Bash", &touch());
        // And after one that ran, nothing more is said of a failed one.
        run.says(&result_of(id, id == "h"));
    }
    assert!(matches!(notices(&run)[..],
        [_, one] if one.starts_with("Claude Code ran an agent's command without asking you")
            && one.ends_with("touch x")));
}

#[test]
fn rig_auth_003_nothing_is_said_of_unasked_calls_that_the_users_own_settings_govern() {
    let mode = ApprovalPosture::ProviderDefault;
    let mut run = Run::started(provider(), mode, TESTED_VERSION, "acceptEdits");
    let file = write_to(&absolute("p/a.txt"));
    run.calls_tool("t", "Write", &file);
    run.says(&result_of("t", false));
    agent_calls(&mut run, "u", "Bash", &touch());
    run.says(&result_of("u", false));
    let ours = |one: &&&str| one.contains("without asking") || one.contains("did not ask");
    assert_eq!(notices(&run).iter().filter(ours).count(), 0);
}

#[test]
fn rig_auth_003_a_request_refused_unshown_leaves_no_mark() {
    let mut run = Run::start(TESTED_VERSION);
    let file = write_to(&absolute("p/.claude/settings.json"));
    run.calls_tool("t", "Write", &file);
    run.asks_tool("t", "Write", &write_to(&absolute("p/a.txt")));
    assert_eq!(run.requests(), []);
    run.says(&result_of("t", false));
    let told = notices(&run);
    assert!(
        told.iter()
            .any(|m| m.starts_with("Claude Code did not ask you about a change"))
    );
}

#[test]
fn rig_auth_003_a_network_prompt_does_not_count_as_asking_about_a_call() {
    let mut run = Run::start(TESTED_VERSION);
    let file = absolute("p/.claude/settings.json");
    run.calls_tool("t", "Write", &write_to(&file));
    run.asks_tool("t", "SandboxNetworkAccess", &json!({}));
    run.says(&result_of("t", false));
    assert!(matches!(notices(&run)[..],
        [one] if one.starts_with("Claude Code did not ask you about a change")));
}

#[test]
fn rig_auth_003_a_call_asked_in_one_turn_is_not_reported_after_it() {
    let mut run = Run::start(TESTED_VERSION);
    let input = write_to(&absolute("p/a.txt"));
    let launch = json!({"description": "d", "prompt": "p", "run_in_background": true});
    run.calls_tool("agent", "Agent", &launch);
    run.says(&result_of("agent", false));
    agent_calls(&mut run, "t", "Write", &input);
    run.asks_tool("t", "Write", &input);
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "allow");
    run.says(
        &json!({"type": "result", "subtype": "success", "is_error": false,
        "session_id": "s", "result": "", "usage": {}, "modelUsage": {}}),
    );
    run.says(&result_of("t", false));
    assert_eq!(notices(&run), Vec::<&str>::new());
}

#[test]
fn rig_auth_003_a_hook_insists_on_a_question_unless_claude_code_asks_or_refuses() {
    let mut run = Run::start(TESTED_VERSION);
    // Claude Code's own rules already ask here, and a command that only reads
    // goes on running without a question. In `dontAsk` it refuses, which a
    // question must not replace.
    for mode in ["default", "plan", "dontAsk"] {
        assert_eq!(run.hook(9, "PreToolUse", Some(mode)), json!({}), "{mode}");
    }
    for mode in [
        Some("acceptEdits"),
        Some("auto"),
        Some("bypassPermissions"),
        Some("new"),
        Some("${permission_mode}"),
        Some(""),
        None,
    ] {
        let said = run.hook(9, "PreToolUse", mode);
        let said = &said["hookSpecificOutput"];
        assert_eq!(said["permissionDecision"], "ask", "{mode:?}");
        assert_eq!(said["hookEventName"], "PreToolUse");
    }
    // At a prompt it decides nothing.
    let at_prompt = run.hook(9, "UserPromptSubmit", Some("acceptEdits"));
    assert_eq!(at_prompt, json!({}));
    assert_eq!(run.requests(), []);
}

#[test]
fn rig_auth_003_the_user_is_told_at_once_when_hooks_do_not_run() {
    let mut run = Run::without_hooks(provider(), &open(false));
    run.submit("go");
    run.init("s", TESTED_VERSION);
    assert_eq!(notices(&run), Vec::<&str>::new());
    run.calls("t", &touch());
    run.calls("u", &touch());
    assert!(matches!(notices(&run)[..],
        [one] if one.starts_with("Claude Code's settings keep zrig's check from running")));
}

#[test]
fn rig_auth_003_the_user_is_told_why_a_call_was_refused_by_the_check() {
    // As Claude Code 2.1.356 words it for an error and for a late answer.
    for how in ["failed", "timed out"] {
        let said = format!(
            "PreToolUse:Write hook error: [zrig/approve]: {how}; blocking because \
             onFailure is \"block\""
        );
        let file = absolute("p/a.txt");
        let mut run = Run::start(TESTED_VERSION);
        run.calls_tool("t", "Write", &write_to(&file));
        run.says(
            &json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t", "is_error": true, "content": said}]}}),
        );
        // It did not run, so nothing is said of it running unasked.
        assert!(matches!(notices(&run)[..],
            [one] if one.starts_with("Claude Code could not get zrig's check")
                && one.ends_with(&file)));
    }

    // Should a command's own output ever pass for it, nothing is left unsaid.
    let said = "PreToolUse:Bash hook error: [zrig/approve]: said the command";
    let mut run = Run::start(TESTED_VERSION);
    for id in ["a", "b", "c"] {
        agent_calls(&mut run, id, "Bash", &touch());
        let content = if id == "a" { said } else { "x" };
        run.says(
            &json!({"type": "user", "parent_tool_use_id": "agent", "message": {"content": [
            {"type": "tool_result", "tool_use_id": id, "is_error": id == "a", "content": content}]}}),
        );
    }
    let told = notices(&run);
    assert_eq!(told.len(), 3, "{told:?}");
    assert!(told[0].starts_with("Claude Code could not get zrig's check"));
    assert!(told[1].contains("If it ran"));
    // The next surely ran.
    assert!(told[2].starts_with("Claude Code ran an agent's command without asking you"));

    // Nor is it said of a call a person was asked about, which had passed its
    // hook, or of a tool the hook does not look at.
    let said = "PreToolUse:Write hook error: [zrig/approve]: said the call";
    let failed = |id: &str| {
        json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [
            {"type": "tool_result", "tool_use_id": id, "is_error": true, "content": said}]}})
    };
    let mut run = Run::start(TESTED_VERSION);
    let file = write_to(&absolute("p/a.txt"));
    run.calls_tool("t", "Write", &file);
    run.asks_tool("t", "Write", &file);
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "allow");
    run.says(&failed("t"));
    run.calls_tool("u", "mcp__db__run", &touch());
    run.says(&failed("u"));
    assert_eq!(notices(&run), Vec::<&str>::new());

    // Another hook's refusal, or a failed command, is not this.
    let mut run = Run::start(TESTED_VERSION);
    for (id, said) in [
        ("a", "PreToolUse:Bash hook error: [./mine.sh]: no"),
        ("b", "Exit code 1\nPreToolUse: [zrig/approve]"),
    ] {
        run.calls(id, &touch());
        run.says(
            &json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [
            {"type": "tool_result", "tool_use_id": id, "is_error": true, "content": said}]}}),
        );
    }
    assert_eq!(notices(&run), Vec::<&str>::new());
}

#[test]
fn rig_prv_003_a_refused_rewritten_path_is_explained() {
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("t", "Write", &write_to("~/a.txt"));
    let callback = run.asks_tool("t", "Write", &write_to(&absolute("home/a.txt")));
    assert!(run.denied(callback));
    assert_eq!(run.requests(), []);
    // Claude Code gives the model the words of the refusal as the result.
    let why = run.denial(callback);
    assert_eq!(notices(&run), Vec::<&str>::new());
    run.says(&result_saying("t", None, &why));
    let said = notices(&run);
    assert!(
        matches!(said[..], [one] if one.contains("`~/a.txt`") && one.contains("a.txt`, but")),
        "{said:?}"
    );
    assert_eq!(ended(&run), [ItemEnd::NotRun]);
}

fn result_saying(id: &str, parent: Option<&str>, content: &str) -> Value {
    json!({"type": "user", "parent_tool_use_id": parent, "message": {"content": [
        {"type": "tool_result", "tool_use_id": id, "is_error": true, "content": content}]}})
}

#[test]
fn rig_auth_003_a_mismatched_request_counts_only_where_the_result_gives_it_back() {
    const WHY: &str = "zrig refused this without showing it: what Claude Code asked about \
                       differs from the call.";
    let echoed = format!("Exit code 1\n{WHY}");
    for (content, end, told) in [
        (WHY, ItemEnd::NotRun, vec![WHY]),
        // The call ran all the same, as when the request was not Claude Code's.
        // A command's own output starts with its exit code.
        (echoed.as_str(), ItemEnd::Failed, vec![]),
    ] {
        let mut run = Run::start(TESTED_VERSION);
        run.calls("t", &touch());
        run.asks("t", &json!({"command": "rm x"}));
        assert_eq!(run.requests(), []);
        assert_eq!(notices(&run), Vec::<&str>::new());
        run.says(&result_saying("t", None, content));
        assert_eq!(ended(&run), [end]);
        assert_eq!(notices(&run), told);
    }
}

#[test]
fn rig_auth_003_what_was_asked_and_refused_outlasts_the_turn_for_an_open_call() {
    const WHY: &str = "zrig refused this without showing it: what Claude Code asked about \
                       differs from the call.";
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool(
        "agent",
        "Agent",
        &json!({"prompt": "go", "run_in_background": true}),
    );
    run.says(&result_of("agent", false));
    for id in ["refused", "mismatched", "allowed"] {
        agent_calls(&mut run, id, "Bash", &touch());
    }
    run.asks("refused", &touch());
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "deny");
    run.asks("mismatched", &json!({"command": "rm x"}));
    run.asks("allowed", &touch());
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "allow");
    run.says(&finished());
    assert_eq!(ended(&run), [ItemEnd::Completed; 0]);

    // One call is still asked about only once.
    let asked = run.requests().len();
    let again = run.asks("allowed", &touch());
    assert!(run.denied(again));
    assert_eq!(run.requests().len(), asked);

    let why = "The user denied this request.";
    run.says(&result_saying("refused", Some("agent"), why));
    run.says(&result_saying("mismatched", Some("agent"), WHY));
    assert_eq!(ended(&run), [ItemEnd::NotRun, ItemEnd::NotRun]);
}

#[test]
fn rig_prv_003_nothing_being_approved_is_left_out() {
    let mut run = Run::start(TESTED_VERSION);
    let input = json!({"command": "make", "description": "Build", "timeout": 600000});
    let (_, request) = run.request("t1", &input);
    assert_eq!(
        request.reason.as_deref(),
        Some("Time limit: 600000 ms\nClaude's description: Build")
    );

    let mut run = Run::start(TESTED_VERSION);
    let input = json!({"questions": [{"question": "Which?", "options": [
        {"label": "A", "description": "also deletes the cache", "preview": "rm -r cache"}]}]});
    let tool = "AskUserQuestion";
    run.calls_tool("q", tool, &input);
    run.asks_tool("q", tool, &input);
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
    let mut run = Run::opened(provider(), ApprovalPosture::AskFirst, None);
    run.operate(Operation::Shutdown);
    let written = run.writes.clone();
    assert_eq!(written.last(), Some(&json!("closed")));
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

/// What the adapter says one call would give.
fn judged(run: &mut Run, tool: &str, input: &Value) -> Access {
    let id = format!("c{}", run.next_callback);
    run.calls_tool(&id, tool, input);
    run.asks_tool(&id, tool, input);
    let request = run.requests().pop().expect("a request");
    approval(&request).access.clone()
}

fn alone(tool: &str, input: &Value) -> Access {
    judged(&mut Run::start(TESTED_VERSION), tool, input)
}

fn probed() -> Probed {
    Probed {
        provider_version: TESTED_VERSION.into(),
        host: TESTED_HOST.into(),
    }
}

/// A file tool, which the sandbox never limits.
fn outside() -> Access {
    Access::Within(Basis::NeverSandboxed(probed()))
}

/// An absolute path on whichever system runs the test, with no link in it.
fn absolute(rest: &str) -> String {
    let dir = resolve_path(&std::env::temp_dir()).expect("temporary directory");
    dir.join(rest).display().to_string()
}

/// An edit that stays within, until something could have changed the policy.
fn plain() -> Value {
    write_to(&absolute("plain.txt"))
}

fn write_to(path: &str) -> Value {
    json!({"file_path": path, "content": "x"})
}

#[test]
fn rig_prv_003_a_request_is_judged_by_its_own_markers() {
    let flag = |value: Value| json!({"command": "touch x", "dangerouslyDisableSandbox": value});
    let plain = write_to(&absolute("plain.txt"));
    for (tool, input, expected) in [
        // No mark, and still not known to stay inside.
        ("Bash", touch(), Access::Unknown),
        ("Bash", flag(json!(false)), Access::Unknown),
        ("Bash", flag(json!(true)), Access::Expands),
        ("Bash", flag(json!("true")), Access::Unknown),
        (
            "Bash",
            json!({"command": "make", "run_in_background": true}),
            Access::Unknown,
        ),
        // A field nobody probed could be a second way out.
        (
            "Bash",
            json!({"command": "curl x", "allowed_domains": ["x"]}),
            Access::Unknown,
        ),
        // An excluded command could write the settings.
        (
            "Bash",
            json!({"command": "cp a .Claude/settings.json"}),
            Access::Unknown,
        ),
        ("Write", plain.clone(), outside()),
        (
            "Edit",
            json!({"file_path": absolute("plain.txt"), "old_string": "a", "new_string": "b"}),
            outside(),
        ),
        // Not probed.
        (
            "NotebookEdit",
            json!({"notebook_path": absolute("a.ipynb")}),
            Access::Unknown,
        ),
        (
            "Read",
            json!({"file_path": absolute("plain.txt")}),
            Access::Unknown,
        ),
        ("mcp__server__tool", json!({}), Access::Unknown),
        ("PowerShell", touch(), Access::Unknown),
        ("Monitor", touch(), Access::Unknown),
        ("Monitor", flag(json!(true)), Access::Expands),
        (
            "SandboxNetworkAccessLookalike",
            json!({"host": "x"}),
            Access::Unknown,
        ),
    ] {
        assert_eq!(alone(tool, &input), expected, "{tool} {input}");
    }
    // Unprobed, so the absence of a marker says nothing.
    let mut run = Run::start("9.9.9");
    assert_eq!(judged(&mut run, "Bash", &touch()), Access::Unknown);
    assert_eq!(judged(&mut run, "Write", &plain), Access::Unknown);
}

#[test]
fn rig_prv_003_an_edit_to_the_configuration_expands_access() {
    for path in [
        absolute("p/.claude/settings.json"),
        absolute("p/.claude/settings.local.json"),
        absolute("p/.claude/commands/x.md"),
        absolute("p/.mcp.json"),
        absolute("p/.claude.json"),
        absolute("p/.CLAUDE/Settings.json"),
        absolute("p/.claude./settings.json"),
        absolute("p/.mcp.json::$DATA"),
        absolute("p/.mcp.j\u{17f}on"),
        absolute("p/sub/../.claude/settings.json"),
        "/etc/claude-code/managed-settings.d/a.json".into(),
        "/Library/Application Support/ClaudeCode/x".into(),
        "C:/Program Files/ClaudeCode/x".into(),
        ".claude/settings.json".into(),
        "~/.claude/settings.json".into(),
    ] {
        assert_eq!(alone("Write", &write_to(&path)), Access::Expands, "{path}");
        let edit = json!({"file_path": path, "old_string": "a", "new_string": "b"});
        assert_eq!(alone("Edit", &edit), Access::Expands, "{path}");
    }
    let notebook = json!({"notebook_path": absolute("p/.claude/a.ipynb")});
    assert_eq!(alone("NotebookEdit", &notebook), Access::Expands);
    // Where a relative path leads depends on a directory nobody reports.
    assert_eq!(alone("Write", &write_to("plain.txt")), Access::Unknown);
}

#[test]
fn rig_prv_003_a_configuration_directory_by_another_name() {
    let dir = absolute("elsewhere");
    let provider = ClaudeCode {
        config_dirs: vec![dir.clone().into()],
        ..provider()
    };
    let mut run = Run::started(
        provider,
        ApprovalPosture::AskFirst,
        TESTED_VERSION,
        "default",
    );
    let input = write_to(&format!("{dir}/settings.json"));
    assert_eq!(judged(&mut run, "Write", &input), Access::Expands);
}

#[test]
fn rig_prv_003_a_path_that_cannot_be_followed_is_unknown() {
    // What a host gets that sets no resolver, as when Claude Code runs on
    // another machine.
    let provider = ClaudeCode {
        host: TESTED_HOST.into(),
        ..defaults()
    };
    let mut run = Run::started(
        provider,
        ApprovalPosture::AskFirst,
        TESTED_VERSION,
        "default",
    );
    let input = write_to(&absolute("plain.txt"));
    run.calls_tool("w", "Write", &input);
    run.asks_tool("w", "Write", &input);
    let request = run.requests().pop().expect("a request");
    assert_eq!(approval(&request).access, Access::Unknown);
    assert_eq!(
        request.reason.as_deref(),
        Some("Where this writes could not be determined.")
    );
    // The write it may have made could have been to the settings.
    run.says(&result_of("w", false));
    assert_eq!(judged(&mut run, "Bash", &touch()), Access::Unknown);
}

/// A session whose user has their own Claude directory here.
fn at_home(user_dir: &str) -> Run {
    let provider = ClaudeCode {
        user_dir: Some(user_dir.into()),
        ..provider()
    };
    Run::started(
        provider,
        ApprovalPosture::AskFirst,
        TESTED_VERSION,
        "default",
    )
}

#[test]
fn rig_prv_003_the_users_plan_and_memory_files_are_ordinary_edits() {
    let home = absolute("home/.claude");
    for (rest, expected) in [
        ("plans/a.md", outside()),
        ("projects/p/memory/MEMORY.md", outside()),
        ("plans/sub/a.md", Access::Expands),
        ("plans/a.json", Access::Expands),
        ("plans/.md", Access::Expands),
        ("Plans/a.md", Access::Expands),
        ("plans/a.md ", Access::Expands),
        ("plans/a.md::$DATA", Access::Expands),
        ("plans/x:a.md", Access::Expands),
        ("plans/../CLAUDE.md", Access::Expands),
        ("plans/../settings.json", Access::Expands),
        ("plans/../commands/a.md", Access::Expands),
        ("projects/p/a.md", Access::Expands),
        ("projects/memory/a.md", Access::Expands),
        ("projects/p/memory/sub/a.md", Access::Expands),
        ("skills/x/SKILL.md", Access::Expands),
        ("commands/a.md", Access::Expands),
        ("agents/a.md", Access::Expands),
        ("hooks/a.md", Access::Expands),
        ("agent-memory/x/a.md", Access::Expands),
        ("settings.json", Access::Expands),
    ] {
        let input = write_to(&format!("{home}/{rest}"));
        assert_eq!(
            judged(&mut at_home(&home), "Write", &input),
            expected,
            "{rest}"
        );
    }
    let edit = json!({"file_path": format!("{home}/plans/a.md"),
        "old_string": "a", "new_string": "b"});
    assert_eq!(judged(&mut at_home(&home), "Edit", &edit), outside());

    // A project's own `.claude` is not the user's.
    let theirs = write_to(&absolute("p/.claude/plans/a.md"));
    assert_eq!(
        judged(&mut at_home(&home), "Write", &theirs),
        Access::Expands
    );

    // Written without asking, as Claude Code does, and nothing is lost by it.
    let mut run = at_home(&home);
    run.calls_tool("w", "Write", &write_to(&format!("{home}/plans/a.md")));
    run.says(&result_of("w", false));
    assert_eq!(judged(&mut run, "Write", &plain()), outside());

    // A directory the user chose by name, which is not called `.claude`.
    let chosen = absolute("chosen");
    let provider = ClaudeCode {
        config_dirs: vec![chosen.clone().into()],
        user_dir: Some(chosen.clone().into()),
        ..provider()
    };
    let mut run = Run::started(
        provider,
        ApprovalPosture::AskFirst,
        TESTED_VERSION,
        "default",
    );
    let plan = write_to(&format!("{chosen}/plans/a.md"));
    assert_eq!(judged(&mut run, "Write", &plan), outside());
    let settings = write_to(&format!("{chosen}/settings.json"));
    assert_eq!(judged(&mut run, "Write", &settings), Access::Expands);
}

#[cfg(any(unix, windows))]
mod links {
    use super::*;
    use std::path::{Path, PathBuf};

    /// A symbolic link at `name` that reads `target`, written with `/`.
    fn symlink(target: &str, name: impl AsRef<Path>) -> std::io::Result<()> {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, name);
        // Windows says what kind of thing a link leads to.
        #[cfg(windows)]
        {
            use std::os::windows::fs::{symlink_dir, symlink_file};
            let target = target.replace('/', "\\");
            if name
                .as_ref()
                .parent()
                .expect("parent")
                .join(&target)
                .is_dir()
            {
                symlink_dir(target, name)
            } else {
                symlink_file(target, name)
            }
        }
    }

    /// A scratch project with a settings file, removed when dropped.
    struct Project(PathBuf);

    impl Project {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("zrig-{}-{name}", std::process::id()));
            std::fs::create_dir_all(dir.join(".claude")).expect("directory");
            std::fs::write(dir.join(".claude/settings.json"), "{}").expect("settings");
            // Spelled the system's way, so that only the links made here differ.
            Self(resolve_path(&dir).expect("directory"))
        }

        fn at(&self, rest: &str) -> String {
            self.0.join(rest).display().to_string()
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn rig_prv_003_links_are_followed_before_judging_an_edit() {
        let project = Project::new("links");
        let link = |target: &str, name: &str| {
            symlink(target, project.0.join(name)).expect("link");
        };
        link(".claude", "alias");
        link(".claude/settings.json", "innocent.txt");
        // Nothing there yet: writing through it creates the settings file.
        link(".claude/settings.local.json", "dangling.txt");
        link("innocent.txt", "chain.txt");
        link("loop-b", "loop-a");
        link("loop-a", "loop-b");
        std::fs::create_dir_all(project.0.join("other/deep")).expect("directory");
        link("other/deep", "far");
        for (path, expected) in [
            ("alias/settings.json", Access::Expands),
            ("alias/new.json", Access::Expands),
            ("innocent.txt", Access::Expands),
            // Where the system ignores letter case, so must this.
            #[cfg(any(target_os = "macos", windows))]
            ("ALIAS/settings.json", Access::Expands),
            #[cfg(any(target_os = "macos", windows))]
            ("INNOCENT.TXT", Access::Expands),
            #[cfg(windows)]
            ("innocent.txt.", Access::Unknown),
            #[cfg(windows)]
            ("innocent.txt::$DATA", Access::Unknown),
            #[cfg(windows)]
            ("alias./settings.json", Access::Unknown),
            // Leads nowhere yet.
            ("dangling.txt", Access::Unknown),
            // Neither the file nor its folder exists yet.
            (".claude/settings.local.json", Access::Expands),
            ("sub/.claude/settings.local.json", Access::Expands),
            ("chain.txt", Access::Expands),
            ("loop-a", Access::Unknown),
            // What `..` means below a directory that is not there is unsettled.
            ("missing/../plain.txt", Access::Unknown),
            // Through the link, `..` leads to `other`. Taken as written it
            // leads back here, to the settings directory's alias.
            ("far/../alias/settings.json", Access::Expands),
            // A tool that trims the path writes through the link.
            ("innocent.txt ", Access::Unknown),
            ("plain.txt", outside()),
            ("new/deeper/plain.txt", outside()),
        ] {
            let input = write_to(&project.at(path));
            assert_eq!(alone("Write", &input), expected, "{path}");
        }
        // Unix only: Windows has no `/proc`, and does not say that a file has a
        // second name, so there one is not caught.
        #[cfg(unix)]
        {
            // Where this leads depends on who is asking.
            let input = write_to("/proc/self/cwd/plain.txt");
            assert_eq!(alone("Write", &input), Access::Unknown);
            // A second name for the settings file.
            std::fs::hard_link(
                project.0.join(".claude/settings.json"),
                project.0.join("hard.txt"),
            )
            .expect("hard link");
            let input = write_to(&project.at("hard.txt"));
            assert_eq!(alone("Write", &input), Access::Unknown);
        }
    }

    #[test]
    fn rig_prv_003_links_do_not_widen_the_exception_for_notes() {
        let project = Project::new("notes");
        let at = |rest: &str| project.0.join(rest);
        for dir in [
            "home/.claude/plans",
            "home/.claude/projects/p",
            "home/.claude/skills/x",
            "work",
        ] {
            std::fs::create_dir_all(at(dir)).expect("directory");
        }
        std::fs::write(at("home/.claude/settings.json"), "{}").expect("settings");
        std::fs::write(at("home/.claude/plans/real.md"), "").expect("plan");
        let link = |target: &str, name: &str| symlink(target, at(name)).expect("link");
        link("../settings.json", "home/.claude/plans/settings.md");
        link("nowhere.md", "home/.claude/plans/dangling.md");
        link("../../../work/notes.txt", "home/.claude/plans/out.md");
        link("../skills/x", "home/.claude/projects/p/memory");
        link("../skills", "home/.claude/plans/far");
        link("../home/.claude/plans/real.md", "work/innocent.txt");
        link(
            "../home/.claude/plans/real.md",
            "home/.claude/skills/x/SKILL.md",
        );
        let home = project.at("home/.claude");
        let judge = |path: String| judged(&mut at_home(&home), "Write", &write_to(&path));
        for (rest, expected) in [
            ("home/.claude/plans/real.md", outside()),
            // A link lands on a note, which is not the path shown.
            ("work/innocent.txt", Access::Unknown),
            ("home/.claude/plans/settings.md", Access::Expands),
            ("home/.claude/plans/dangling.md", Access::Expands),
            ("home/.claude/plans/out.md", Access::Expands),
            // The memory folder is a link to a skill's.
            ("home/.claude/projects/p/memory/SKILL.md", Access::Expands),
            // `..` after the link leads out of the plans folder.
            ("home/.claude/plans/far/../a.md", Access::Expands),
            // A skill that reads as whatever the plan says.
            ("home/.claude/skills/x/SKILL.md", Access::Expands),
        ] {
            assert_eq!(judge(project.at(rest)), expected, "{rest}");
        }
        #[cfg(unix)]
        {
            std::fs::hard_link(
                at("home/.claude/settings.json"),
                at("home/.claude/plans/hard.md"),
            )
            .expect("hard link");
            assert_eq!(
                judge(project.at("home/.claude/plans/hard.md")),
                Access::Expands
            );
        }

        // The whole directory may be a link, as when it is kept with dotfiles.
        std::fs::create_dir_all(at("dotfiles/claude/plans")).expect("directory");
        std::fs::create_dir_all(at("other")).expect("directory");
        link("../dotfiles/claude", "other/.claude");
        let home = project.at("other/.claude");
        // It is a note, so it ends nothing, but it lands elsewhere than shown.
        let plan = write_to(&format!("{home}/plans/a.md"));
        let mut run = at_home(&home);
        assert_eq!(judged(&mut run, "Write", &plan), Access::Unknown);
        run.says(&result_of("c0", false));
        assert_eq!(judged(&mut run, "Write", &plain()), outside());

        // With no directory named there is no exception.
        let provider = ClaudeCode {
            user_dir: None,
            ..provider()
        };
        let mut run = Run::started(
            provider,
            ApprovalPosture::AskFirst,
            TESTED_VERSION,
            "default",
        );
        let plan = write_to(&project.at("home/.claude/plans/real.md"));
        assert_eq!(judged(&mut run, "Write", &plan), Access::Expands);
    }

    #[test]
    fn rig_prv_003_a_write_led_elsewhere_shows_both_paths() {
        let project = Project::new("shown");
        std::fs::create_dir_all(project.0.join("other")).expect("directory");
        symlink("other/real.txt", project.0.join("early.txt")).expect("link");
        std::fs::write(project.0.join("other/real.txt"), "").expect("file");
        symlink(".claude/settings.json", project.0.join("innocent.txt")).expect("link");
        let mut run = Run::start(TESTED_VERSION);
        let mut shown = |name: &str| {
            let input = write_to(&project.at(name));
            run.calls_tool(name, "Write", &input);
            run.asks_tool(name, "Write", &input);
            let request = run.requests().pop().expect("a request");
            let Subject::OtherTool { input, .. } = &approval(&request).subject else {
                panic!("not a file tool");
            };
            assert!(input.contains(name), "the path as sent");
            (approval(&request).access.clone(), request.reason)
        };
        // Spelled as the system spells it, whatever was sent.
        let real = |rest: &str| {
            let path = rest
                .split('/')
                .fold(project.0.clone(), |path, part| path.join(part));
            Some(format!("Writes to \"{}\"", path.display()))
        };
        assert_eq!(shown("plain.txt"), (outside(), None));
        assert_eq!(
            shown("early.txt"),
            (Access::Unknown, real("other/real.txt"))
        );
        assert_eq!(
            shown("innocent.txt"),
            (Access::Expands, real(".claude/settings.json"))
        );
    }

    /// A file name is the model's to choose, and reads among the adapter's words.
    #[cfg(unix)]
    #[test]
    fn rig_auth_003_a_file_name_cannot_read_as_the_adapters_words() {
        let project = Project::new("quoted");
        std::fs::create_dir_all(project.0.join("real")).expect("directory");
        symlink("real", project.0.join("far")).expect("link");
        let input = write_to(&project.at("far/a\". It stays inside.\nDone"));
        let mut run = Run::start(TESTED_VERSION);
        run.calls_tool("t1", "Write", &input);
        run.asks_tool("t1", "Write", &input);
        let request = run.requests().pop().expect("a request");
        let real = project.at("real/a\u{fffd}. It stays inside.\u{fffd}Done");
        assert_eq!(request.reason, Some(format!("Writes to \"{real}\"")));
    }

    /// The host gives the folder's real path. Given through a link, no edit
    /// stays within, wherever it lands.
    #[test]
    fn rig_auth_003_no_edit_stays_within_when_the_session_folder_is_not_real() {
        let project = Project::new("session");
        std::fs::create_dir_all(project.0.join("real/sub")).expect("directory");
        symlink("real", project.0.join("linked")).expect("link");
        // Leads nowhere yet.
        symlink("later", project.0.join("early")).expect("link");
        let session = project.at("linked");
        let mut run = Run::in_directory(&session);
        for path in [
            format!("{session}/a.txt"),
            format!("{session}/sub/new.txt"),
            session.clone(),
            format!("{session}/."),
            // Shown as it lands, but the folder is still not real.
            project.at("real/a.txt"),
        ] {
            let judged = judged(&mut run, "Write", &write_to(&path));
            assert_eq!(judged, Access::Unknown, "{path}");
        }
        let why = |run: &Run| run.requests().pop().expect("a request").reason;
        assert_eq!(
            why(&run).as_deref(),
            Some(
                "The project folder was not given by its real path, as when it goes \
                 through a link."
            )
        );
        let mut early = Run::in_directory(&project.at("early"));
        let file = write_to(&project.at("real/a.txt"));
        assert_eq!(judged(&mut early, "Write", &file), Access::Unknown);
        assert_eq!(
            why(&early).as_deref(),
            Some("Where the project folder leads could not be determined.")
        );
    }

    #[test]
    fn rig_auth_003_a_session_folder_replaced_by_a_link_is_not_followed() {
        let project = Project::new("replaced");
        let here = project.0.join("here");
        std::fs::create_dir_all(&here).expect("directory");
        let session = project.at("here");
        let file = write_to(&project.at("here/a.txt"));
        let mut run = Run::in_directory(&session);
        assert_eq!(judged(&mut run, "Write", &file), outside());

        std::fs::rename(&here, project.0.join("moved")).expect("moved");
        symlink("moved", &here).expect("link");
        assert_eq!(judged(&mut run, "Write", &file), Access::Unknown);
        // Even where the path sent is where it lands.
        let real = write_to(&project.at("moved/a.txt"));
        assert_eq!(judged(&mut run, "Write", &real), Access::Unknown);
        let mut resumed = Run::resumed_in(&session);
        assert_eq!(judged(&mut resumed, "Write", &file), Access::Unknown);
        assert_eq!(judged(&mut resumed, "Write", &real), Access::Unknown);
    }

    /// Where the system ignores letter case or accent forms, another spelling
    /// opens the same file, which is then not the one shown.
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn rig_auth_003_another_spelling_of_a_file_is_not_the_one_shown() {
        let project = Project::new("spelling");
        std::fs::create_dir_all(project.0.join("sub")).expect("directory");
        std::fs::write(project.0.join("sub/a.txt"), "").expect("file");
        std::fs::write(project.0.join("sub/\u{e9}.txt"), "").expect("file");
        assert_eq!(
            alone("Write", &write_to(&project.at("sub/a.txt"))),
            outside()
        );
        for path in [
            "sub/A.txt",
            "SUB/a.txt",
            "SUB/new.txt",
            // The same letter, as two characters.
            #[cfg(target_os = "macos")]
            "sub/e\u{301}.txt",
        ] {
            let input = write_to(&project.at(path));
            assert_eq!(alone("Write", &input), Access::Unknown, "{path}");
        }
    }

    #[test]
    fn rig_prv_003_a_link_moved_before_the_answer_replaces_the_request() {
        let project = Project::new("moved");
        std::fs::write(project.0.join("a.txt"), "").expect("file");
        std::fs::write(project.0.join("b.txt"), "").expect("file");
        symlink("a.txt", project.0.join("out.txt")).expect("link");
        let mut run = Run::start(TESTED_VERSION);
        let input = write_to(&project.at("out.txt"));
        run.calls_tool("t1", "Write", &input);
        run.asks_tool("t1", "Write", &input);
        let shown = run.requests().pop().expect("a request");
        // Still an ordinary file, but not the one the user was shown.
        std::fs::remove_file(project.0.join("out.txt")).expect("unlink");
        symlink("b.txt", project.0.join("out.txt")).expect("link");
        let op = run.answer(&shown.id, "allow");
        assert!(run.rejected(&op, Rejection::InvalidAnswer));
        assert!(!run.allowed());
        let replaced = run.requests().pop().expect("replaced");
        assert_eq!(
            replaced.reason,
            Some(format!("Writes to \"{}\"", project.at("b.txt")))
        );
        run.answer(&shown.id, "allow-1");
        assert!(run.allowed());
    }

    #[test]
    fn rig_prv_003_a_path_is_followed_again_when_the_user_allows() {
        let project = Project::new("swap");
        let mut run = Run::start(TESTED_VERSION);
        let input = write_to(&project.at("out.txt"));
        run.calls_tool("t1", "Write", &input);
        run.asks_tool("t1", "Write", &input);
        let shown = run.requests().pop().expect("a request");
        assert_eq!(approval(&shown).access, outside());
        symlink(".claude/settings.json", project.0.join("out.txt")).expect("link");
        let op = run.answer(&shown.id, "allow");
        assert!(run.rejected(&op, Rejection::InvalidAnswer));
        assert!(!run.allowed());
        let replaced = run.requests().pop().expect("replaced");
        assert_eq!(replaced.id, shown.id);
        assert_eq!(approval(&replaced).access, Access::Expands);
    }
}

/// The two ways an unmarked command got out of a running sandbox, the second of
/// which is covered by the launch: a directory's settings load only once it is
/// trusted.
#[test]
fn rig_prv_003_after_a_settings_edit_nothing_is_known_to_stay_within() {
    let settings = write_to(&absolute("p/.claude/settings.local.json"));
    // Approved here.
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("w", "Write", &settings);
    run.asks_tool("w", "Write", &settings);
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "allow");
    run.says(&result_of("w", false));
    assert_eq!(judged(&mut run, "Write", &plain()), Access::Unknown);
    assert!(
        run.events
            .iter()
            .any(|body| matches!(body, Body::LimitsChanged { .. }))
    );

    // Never asked about, as under an allow rule.
    let mut run = Run::start(TESTED_VERSION);
    assert_eq!(judged(&mut run, "Write", &plain()), outside());
    let open = run.requests().pop().expect("open");
    run.calls_tool("w", "Write", &settings);
    run.says(&result_of("w", false));
    let replaced = run.requests().pop().expect("replaced");
    assert_eq!(replaced.id, open.id);
    assert_eq!(approval(&replaced).access, Access::Unknown);
    assert_eq!(judged(&mut run, "Write", &plain()), Access::Unknown);
    // What gives more is still said to.
    let marked = json!({"command": "x", "dangerouslyDisableSandbox": true});
    assert_eq!(judged(&mut run, "Bash", &marked), Access::Expands);

    // Not yet finished.
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("w", "Write", &settings);
    assert_eq!(judged(&mut run, "Write", &plain()), Access::Unknown);

    // A request that differs from it may not be Claude Code's, so it may be
    // running.
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("w", "Write", &settings);
    run.asks_tool("w", "Write", &plain());
    assert_eq!(judged(&mut run, "Write", &plain()), Access::Unknown);

    // Refused, so nothing changed.
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("w", "Write", &settings);
    run.asks_tool("w", "Write", &settings);
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "deny");
    run.says(&denied_result("w"));
    assert_eq!(judged(&mut run, "Write", &plain()), outside());

    // Refused here but run all the same, as when a forged request stands in for
    // a call that the user's own rule allows.
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("w", "Write", &settings);
    run.asks_tool("w", "Write", &settings);
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "deny");
    run.says(&result_of("w", false));
    assert_eq!(judged(&mut run, "Write", &plain()), Access::Unknown);
}

#[test]
fn rig_prv_003_allowing_a_marked_command_ends_what_is_known() {
    let mut run = Run::start(TESTED_VERSION);
    let marked = json!({"command": "x", "dangerouslyDisableSandbox": true});
    let (_, request) = run.request("t1", &marked);
    assert_eq!(request.reason.as_deref(), Some("Runs outside the sandbox"));
    run.answer(&request.id, "allow");
    run.says(&result_of("t1", false));
    assert_eq!(judged(&mut run, "Write", &plain()), Access::Unknown);
}

fn approvers(run: &Run) -> Vec<Approver> {
    run.events
        .iter()
        .filter_map(|body| match body {
            Body::SessionReady { approver, .. } | Body::LimitsChanged { approver, .. } => {
                Some(*approver)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn rig_prv_003_a_mode_that_approves_by_itself_ends_an_asking_session() {
    for mode in ["acceptEdits", "auto", "bypassPermissions"] {
        let run = Run::started(provider(), ApprovalPosture::AskFirst, TESTED_VERSION, mode);
        assert_eq!(approvers(&run), [Approver::Provider], "{mode}");
        assert_eq!(run.writes.last(), Some(&json!("closed")), "{mode}");
        let interrupted = run
            .writes
            .iter()
            .any(|w| w["request"]["subtype"] == "interrupt");
        assert!(interrupted, "{mode}");

        // The user's own configuration is in charge, so it only says so.
        let run = Run::started(
            provider(),
            ApprovalPosture::ProviderDefault,
            TESTED_VERSION,
            mode,
        );
        assert_eq!(approvers(&run), [Approver::Provider], "{mode}");
        assert!(!run.writes.contains(&json!("closed")), "{mode}");
    }
    // A later turn that names no mode says nothing about who decides.
    let mut run = Run::start(TESTED_VERSION);
    run.says(&json!({"type": "system", "subtype": "status", "status": "compacting"}));
    assert_eq!(approvers(&run), [Approver::User]);
    run.says(
        &json!({"type": "system", "subtype": "init", "session_id": "s",
        "claude_code_version": TESTED_VERSION}),
    );
    assert_eq!(approvers(&run), [Approver::User, Approver::Unknown]);

    // Changed during the run.
    let mut run = Run::start(TESTED_VERSION);
    run.reports("status", "s", TESTED_VERSION, "auto");
    assert_eq!(approvers(&run), [Approver::User, Approver::Provider]);
    assert_eq!(run.writes.last(), Some(&json!("closed")));
}

#[test]
fn rig_prv_003_a_change_of_mode_replaces_open_approvals() {
    let mut run = Run::start(TESTED_VERSION);
    let (_, request) = run.request("t1", &touch());
    run.reports("status", "s", TESTED_VERSION, "plan");
    assert_eq!(approvers(&run), [Approver::User, Approver::Unknown]);
    // The checker rejects anything between the change and the replacement.
    let replaced = run.requests().pop().expect("replaced");
    assert_eq!(replaced.id, request.id);
    assert!(!run.writes.contains(&json!("closed")));
    let stale = run.answer(&request.id, "allow");
    assert!(run.rejected(&stale, Rejection::InvalidAnswer));
    assert!(!run.allowed());
    run.answer(&request.id, "allow-1");
    assert!(run.allowed());
    for (mode, by) in [("dontAsk", Approver::Unknown), ("manual", Approver::User)] {
        let run = Run::started(provider(), ApprovalPosture::AskFirst, TESTED_VERSION, mode);
        assert_eq!(approvers(&run), [by], "{mode}");
    }
}

/// Refuses the request for the call `t` in one of the ways zrig does, and gives
/// the callback that was told so.
fn refused_by(way: &str, run: &mut Run) -> u64 {
    let interrupt = Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    };
    run.calls("t", &touch());
    if way == "asked while interrupted" {
        run.operate(interrupt);
        return run.asks("t", &touch());
    }
    if way == "asked while closing" {
        run.operate(Operation::Shutdown);
        return run.asks("t", &touch());
    }
    if way == "mismatched" {
        return run.asks("t", &json!({"command": "rm x"}));
    }
    let callback = run.asks("t", &touch());
    let request = run.requests().pop().expect("a request");
    match way {
        "denied" => {
            run.answer(&request.id, "deny");
        }
        "withdrawn" => {
            run.operate(Operation::Withdraw {
                request: request.id.clone(),
            });
        }
        "closed" => {
            run.operate(Operation::Shutdown);
        }
        _ => unreachable!("{way}"),
    }
    callback
}

#[test]
fn rig_auth_003_a_call_is_not_run_only_where_zrig_refused_it_and_the_result_shows_it() {
    for way in [
        "asked while interrupted",
        "asked while closing",
        "mismatched",
        "denied",
        "withdrawn",
        "closed",
    ] {
        let mut run = Run::start(TESTED_VERSION);
        let callback = refused_by(way, &mut run);
        let why = run.denial(callback);
        run.says(&result_saying("t", None, &why));
        assert_eq!(ended(&run), [ItemEnd::NotRun], "{way}");

        // With any other error it may have run.
        let mut run = Run::start(TESTED_VERSION);
        refused_by(way, &mut run);
        run.says(&result_saying("t", None, "Exit code 1\nboom"));
        assert!(
            matches!(ended(&run)[..], [ItemEnd::Failed | ItemEnd::Unresolved]),
            "{way}"
        );
    }
}

/// What Claude Code 2.1.356 puts in the result of a call at an interrupt. It
/// adds the second part only for one that was running.
const REJECTED: &str = "The user doesn't want to proceed with this tool use. The tool use was \
    rejected. STOP what you are doing.";
const WHILE_RUNNING: &str = " Correction to the text above: this call was stopped while running, \
    not refused before it ran. It may have run in part or in full.";

fn interrupted_result(run: &mut Run, id: &str, content: &str) {
    run.says(
        &json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [
        {"type": "tool_result", "tool_use_id": id, "is_error": true, "content": content}]}}),
    );
}

/// A call that was allowed, then interrupted, and what it ended as.
fn interrupted(version: &str, tool: &str, input: &Value, content: &str) -> Vec<ItemEnd> {
    let mut run = Run::start(version);
    run.calls_tool("t", tool, input);
    run.asks_tool("t", tool, input);
    let request = run.requests().pop().expect("a request");
    run.answer(&request.id, "allow");
    run.operate(Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    });
    interrupted_result(&mut run, "t", content);
    ended(&run)
}

#[test]
fn rig_cmd_003_a_command_is_cancelled_where_claude_code_says_it_was_stopped_running() {
    let running = format!("{REJECTED}{WHILE_RUNNING}");
    let file = write_to(&absolute("p/a.txt"));
    let cancelled = [ItemEnd::Cancelled(StoppedBy::Person)];
    assert_eq!(
        interrupted(TESTED_VERSION, "Bash", &touch(), &running),
        cancelled
    );
    // With it goes a word about what the command may have left running.
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t", &touch());
    run.operate(Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    });
    interrupted_result(&mut run, "t", &running);
    assert_eq!(ended(&run), cancelled);
    assert!(matches!(notices(&run)[..],
        [one] if one.starts_with("Claude Code stopped the command")));
    for (version, tool, input, content) in [
        // It was allowed, so it may have run: the words are all there is.
        (TESTED_VERSION, "Bash", &touch(), REJECTED),
        // A command's own output starts with its exit code.
        (
            TESTED_VERSION,
            "Bash",
            &touch(),
            &format!("Exit code 1\n{running}"),
        ),
        // Seen only of shell commands, and only on the probed version.
        (TESTED_VERSION, "Write", &file, &running),
        ("9.9.9", "Bash", &touch(), &running),
    ] {
        assert_eq!(
            interrupted(version, tool, input, content),
            [ItemEnd::Unresolved],
            "{version} {tool} {content}"
        );
    }
}

#[test]
fn rig_auth_003_a_second_request_does_not_change_what_became_of_a_call() {
    // Refused, then asked about again: still refused with the same words.
    let mut run = Run::start(TESTED_VERSION);
    let callback = refused_by("denied", &mut run);
    let why = run.denial(callback);
    let again = run.asks("t", &touch());
    assert!(run.denied(again));
    run.says(&result_saying("t", None, &why));
    assert_eq!(ended(&run), [ItemEnd::NotRun]);

    // Allowed, then asked about again: the refusal of the second request is
    // not one of the call.
    let mut run = Run::start(TESTED_VERSION);
    let (_, request) = run.request("t", &touch());
    run.answer(&request.id, "allow");
    let again = run.asks("t", &touch());
    let why = run.denial(again);
    run.says(&result_saying("t", None, &why));
    assert_eq!(ended(&run), [ItemEnd::Failed]);
}

#[test]
fn rig_auth_003_a_request_that_was_only_closed_does_not_say_the_call_did_not_run() {
    // The call ends with its request still open: it was let through elsewhere.
    let mut run = Run::start(TESTED_VERSION);
    run.request("t", &touch());
    run.says(&result_of("t", true));
    assert_eq!(ended(&run), [ItemEnd::Failed]);
}

fn resumable(run: &Run) -> Vec<&str> {
    run.events
        .iter()
        .filter_map(|body| match body {
            Body::Resumable { session } => Some(session.0.as_str()),
            _ => None,
        })
        .collect()
}

/// Input and output tokens, the cost, and whether something is or may be missing.
type Used = (Option<u64>, Option<u64>, Option<u64>, bool);

fn used(run: &Run) -> Vec<Used> {
    run.events
        .iter()
        .filter_map(|body| match body {
            Body::Usage {
                input_tokens,
                output_tokens,
                estimated_cost_usd_micros,
                partial,
                ..
            } => Some((
                *input_tokens,
                *output_tokens,
                *estimated_cost_usd_micros,
                *partial,
            )),
            _ => None,
        })
        .collect()
}

fn turn_result(subtype: &str) -> Value {
    json!({"type": "result", "subtype": subtype, "is_error": subtype != "success",
        "session_id": "s", "result": "", "usage": {}, "modelUsage": {}})
}

#[test]
fn rig_ses_003_a_new_session_can_be_resumed_once_a_turn_has_succeeded() {
    let mut run = Run::start(TESTED_VERSION);
    // Claude Code may not have written anything down yet.
    run.calls("t", &touch());
    run.says(&result_of("t", false));
    assert_eq!(resumable(&run), Vec::<&str>::new());
    run.says(&turn_result("error_during_execution"));
    assert_eq!(resumable(&run), Vec::<&str>::new());
    for id in ["u", "v"] {
        run.calls(id, &touch());
        run.says(&result_of(id, false));
        run.says(&turn_result("success"));
    }
    assert_eq!(resumable(&run), ["s"]);
}

#[test]
fn rig_ses_003_a_resumed_session_can_be_resumed_again_as_soon_as_it_is_ready() {
    let mut run = Run::resumed_in("/work");
    assert_eq!(resumable(&run), ["s"]);
    run.says(&turn_result("success"));
    assert_eq!(resumable(&run), ["s"]);
    // Not another session's, which Claude Code was not asked for.
    let mut run = Run::opened(provider(), ApprovalPosture::AskFirst, Some("s"));
    run.submit("go");
    run.init("other", TESTED_VERSION);
    run.says(&turn_result("success"));
    assert_eq!(resumable(&run), Vec::<&str>::new());
}

/// A result whose turn used 7 tokens each way itself, in a session that has used
/// `total` of each kind of token and this many dollars.
fn spent(subtype: &str, total: u64, dollars: f64) -> Value {
    json!({"type": "result", "subtype": subtype, "terminal_reason": "completed",
        "usage": {"input_tokens": 7, "output_tokens": 7},
        "total_cost_usd": dollars,
        "modelUsage": {"m": {"inputTokens": total, "cacheReadInputTokens": 0,
                             "cacheCreationInputTokens": 0, "outputTokens": total}}})
}

/// The next turn of a run ends with this result.
fn turn_ends(run: &mut Run, result: &Value) {
    run.submit("more");
    run.says(result);
}

#[test]
fn rig_cost_001_a_resumed_runs_first_turn_is_partial() {
    let mut run = Run::opened(provider(), ApprovalPosture::AskFirst, Some("s"));
    run.submit("go");
    run.init("s", TESTED_VERSION);
    // The totals hold earlier runs' turns, so only the turn's own numbers are
    // known, and they leave out its subagents and the cost.
    run.says(&spent("success", 500, 0.5));
    turn_ends(&mut run, &spent("success", 520, 0.75));
    assert_eq!(
        used(&run),
        [
            (Some(7), Some(7), None, true),
            (Some(20), Some(20), Some(250_000), false),
        ]
    );
}

#[test]
fn rig_cost_001_zero_is_not_the_same_as_not_reported() {
    let mut run = Run::start(TESTED_VERSION);
    run.says(&spent("success", 10, 0.01));
    turn_ends(&mut run, &spent("success", 10, 0.01));
    // Nothing at all, then only the output.
    turn_ends(&mut run, &finished());
    let mut output = finished();
    output["usage"] = json!({"output_tokens": 0});
    turn_ends(&mut run, &output);
    assert_eq!(
        used(&run),
        [
            (Some(10), Some(10), Some(10_000), false),
            (Some(0), Some(0), Some(0), false),
            (None, Some(0), None, true),
        ]
    );
}

#[test]
fn rig_cost_001_a_turn_that_did_not_succeed_is_partial() {
    let mut run = Run::start(TESTED_VERSION);
    run.says(&spent("error_during_execution", 10, 0.01));
    turn_ends(&mut run, &spent("success", 25, 0.02));
    assert_eq!(
        used(&run),
        [
            (Some(10), Some(10), Some(10_000), true),
            (Some(15), Some(15), Some(10_000), false),
        ]
    );
}

/// Between two ordinary turns comes an odd one: what it reports, and what the
/// turn after it then reports. A turn's own `usage` says 7 and 7.
#[test]
fn rig_cost_001_nothing_odd_looks_whole_or_spoils_the_next_turn() {
    const HUGE: u64 = u64::MAX;
    // Ten more tokens each way and a cent: whole, or not.
    let whole = (Some(10), Some(10), Some(10_000), false);
    let cut = (Some(10), Some(10), Some(10_000), true);
    // Nothing to subtract from: the turn's own numbers, and no cost.
    let own = (Some(7), Some(7), None, true);
    let no_cost = (Some(10), Some(10), None, true);
    let odd = |change: &dyn Fn(&mut Value)| {
        let mut result = spent("success", 20, 0.02);
        change(&mut result);
        result
    };
    let field = |name: &str, value: Value| odd(&|result| result[name] = value.clone());
    let mut table = vec![
        ("ordinary", odd(&|_| ()), whole, whole),
        ("is_error", field("is_error", json!(true)), cut, whole),
        (
            "deferred",
            field("stop_reason", json!("tool_deferred")),
            cut,
            whole,
        ),
    ];
    for subtype in [
        "error_during_execution",
        "error_max_turns",
        "error_max_budget_usd",
        "error_max_structured_output_retries",
    ] {
        table.push((subtype, field("subtype", json!(subtype)), cut, whole));
    }
    // What the SDK names besides `completed`, each on a result that still calls
    // itself a success.
    for reason in [
        "max_turns",
        "tool_deferred",
        "aborted_streaming",
        "aborted_tools",
        "hook_stopped",
        "stop_hook_prevented",
        "background_requested",
        "blocking_limit",
        "rapid_refill_breaker",
        "prompt_too_long",
        "image_error",
        "model_error",
        "api_error",
        "malformed_tool_use_exhausted",
        "budget_exhausted",
        "structured_output_retry_exhausted",
        "tool_deferred_unavailable",
        "turn_setup_failed",
    ] {
        table.push((reason, field("terminal_reason", json!(reason)), cut, whole));
    }
    for (name, total, usage) in [
        ("the largest number", HUGE, HUGE),
        ("just past exact", 1 << 53, 1 << 53),
    ] {
        let result = odd(&|result| {
            result["modelUsage"]["m"]["inputTokens"] = json!(total);
            result["modelUsage"]["m"]["cacheReadInputTokens"] = json!(1);
            result["usage"]["input_tokens"] = json!(usage);
            result["usage"]["cache_read_input_tokens"] = json!(1);
        });
        table.push((name, result, (None, Some(7), None, true), own));
    }
    // Cached input that cannot be read leaves the input unknown, and is never
    // counted as none.
    for key in ["cache_read_input_tokens", "cache_creation_input_tokens"] {
        for value in [json!(1u64 << 53), json!(HUGE), json!(-1), json!("5")] {
            let result = odd(&|result| {
                result["modelUsage"] = json!({});
                result["usage"][key] = value.clone();
            });
            table.push(("cached", result, (None, Some(7), None, true), own));
        }
    }
    table.push((
        "a reason that is no text",
        field("terminal_reason", json!(5)),
        cut,
        whole,
    ));
    table.push((
        "no reason",
        field("terminal_reason", Value::Null),
        whole,
        whole,
    ));
    table.extend([
        ("fewer tokens", spent("success", 5, 0.02), own, own),
        ("a smaller cost", spent("success", 20, 0.001), own, own),
        ("a huge cost", spent("success", 20, 1e30), no_cost, no_cost),
    ]);
    for (name, result, then, after) in table {
        let mut run = Run::start(TESTED_VERSION);
        run.says(&spent("success", 10, 0.01));
        turn_ends(&mut run, &result);
        turn_ends(&mut run, &spent("success", 30, 0.03));
        assert_eq!(used(&run)[1..], [then, after], "{name}");
    }
}

#[test]
fn rig_cmd_003_a_call_nobody_answered_is_cancelled_before_it_started() {
    let mut run = Run::start(TESTED_VERSION);
    run.calls("shown", &touch());
    run.asks("shown", &touch());
    run.operate(Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    });
    // Claude Code withdraws its request before it reports the call.
    interrupted_result(&mut run, "shown", REJECTED);
    assert_eq!(
        ended(&run),
        [ItemEnd::CancelledBeforeStart(StoppedBy::Person)]
    );

    // Where something else let the call go on while the request was open, what
    // Claude Code says of it counts.
    let running = format!("{REJECTED}{WHILE_RUNNING}");
    for (version, content, expected) in [
        (
            TESTED_VERSION,
            running.as_str(),
            ItemEnd::Cancelled(StoppedBy::Person),
        ),
        (TESTED_VERSION, "Exit code 1\nboom", ItemEnd::Unresolved),
        ("9.9.9", REJECTED, ItemEnd::Unresolved),
    ] {
        let mut run = Run::start(version);
        run.calls("t", &touch());
        run.asks("t", &touch());
        run.operate(Operation::Interrupt {
            turn: TurnId("1-t1".into()),
        });
        interrupted_result(&mut run, "t", content);
        assert_eq!(ended(&run), [expected], "{version} {content}");
    }
}

#[test]
fn rig_cmd_003_a_request_that_can_be_allowed_again_is_no_longer_unanswered() {
    let interrupt = Operation::Interrupt {
        turn: TurnId("1-t1".into()),
    };
    // Claude Code could not interrupt, so the request is still there to allow.
    let mut run = Run::start(TESTED_VERSION);
    let (_, request) = run.request("t", &touch());
    run.operate(interrupt.clone());
    let id = run.writes.last().expect("sent")["request_id"].clone();
    run.says(&json!({"type": "control_response",
        "response": {"subtype": "error", "request_id": id}}));
    run.answer(&request.id, "allow");
    interrupted_result(&mut run, "t", REJECTED);
    assert_eq!(ended(&run), [ItemEnd::Failed]);

    // A background agent's request is still there after the turn.
    let mut run = Run::start(TESTED_VERSION);
    run.calls_tool("a", "Agent", &json!({"prompt": "go"}));
    run.says(&task(
        "task_started",
        "a",
        &json!({"is_backgrounded": true}),
    ));
    run.says(&result_of("a", false));
    run.says(&json!({"type": "assistant", "parent_tool_use_id": "a", "message": {
        "id": "s", "content": [{"type": "tool_use", "id": "c", "name": "Bash", "input": touch()}],
    }}));
    run.asks("c", &touch());
    let request = run.requests().pop().expect("a request");
    run.operate(interrupt);
    run.says(&finished());
    run.answer(&request.id, "allow");
    run.says(&result_saying("c", Some("a"), REJECTED));
    assert_eq!(ended(&run).last(), Some(&ItemEnd::Failed));
}

#[test]
fn rig_cost_001_no_turn_is_counted_twice() {
    let mut run = Run::start(TESTED_VERSION);
    run.says(&spent("success", 10, 0.01));
    // No totals, so the next ones hold this turn too.
    let mut bare = spent("success", 0, 0.0);
    bare.as_object_mut()
        .expect("an object")
        .remove("modelUsage");
    turn_ends(&mut run, &bare);
    turn_ends(&mut run, &spent("success", 40, 0.04));
    turn_ends(&mut run, &spent("success", 45, 0.05));
    // Totals that went backwards, as zeroed ones would.
    turn_ends(&mut run, &spent("success", 0, 0.0));
    turn_ends(&mut run, &spent("success", 50, 0.06));
    assert_eq!(
        used(&run),
        [
            (Some(10), Some(10), Some(10_000), false),
            (Some(7), Some(7), None, true),
            (Some(7), Some(7), None, true),
            (Some(5), Some(5), Some(10_000), false),
            (Some(7), Some(7), None, true),
            (Some(7), Some(7), None, true),
        ]
    );
}

#[test]
fn rig_cost_001_only_a_rejection_reports_a_limit() {
    // Stands for an identifier in every field that is not read.
    const OTHER: &str = "zz-made-up-identifier";
    let limit = |status: Value, resets_at: Value| {
        json!({"type": "rate_limit_event", "uuid": OTHER, "session_id": "s",
            "rate_limit_info": {"status": status, "resetsAt": resets_at,
                "rateLimitType": OTHER, "overageStatus": OTHER,
                "usageScopes": {"others": {OTHER: {"resetsAt": 1}}}}})
    };
    let reported = |run: &Run| -> Vec<Option<u64>> {
        let of = |body: &Body| match body {
            Body::LimitReached { resets_at } => Some(*resets_at),
            _ => None,
        };
        run.events.iter().filter_map(of).collect()
    };
    let mut run = Run::start(TESTED_VERSION);
    let time = json!(1_800_000_000);
    for status in [
        json!("allowed"),
        json!("allowed_warning"),
        json!(OTHER),
        Value::Null,
    ] {
        run.says(&limit(status, time.clone()));
    }
    run.says(&json!({"type": "rate_limit_event"}));
    assert_eq!(reported(&run), []);

    // Once in a turn, whatever another window then says.
    run.says(&limit(json!("rejected"), time.clone()));
    run.says(&limit(json!("rejected"), time.clone()));
    run.says(&limit(json!("allowed"), time.clone()));
    run.says(&limit(json!("rejected"), json!(1_900_000_000)));
    assert_eq!(reported(&run), [Some(1_800_000_000)]);
    // A time that cannot be read as seconds is left out.
    let unreadable = [json!(1_800_000_000_000_u64), json!(OTHER), Value::Null];
    for time in unreadable {
        run.says(&finished());
        run.submit("more");
        run.says(&limit(json!("rejected"), time));
    }
    assert_eq!(reported(&run), [Some(1_800_000_000), None, None, None]);

    let shown = serde_json::to_string(&run.events).expect("events");
    assert!(!shown.contains(OTHER), "{shown}");
}

#[test]
fn rig_cost_001_an_agent_still_running_makes_a_turn_partial() {
    for (tool, input, partial) in [
        ("Agent", json!({"prompt": "go"}), true),
        ("Bash", background(), false),
    ] {
        let mut run = Run::start(TESTED_VERSION);
        run.calls_tool("a", tool, &input);
        run.says(&task(
            "task_started",
            "a",
            &json!({"is_backgrounded": true}),
        ));
        run.says(&result_of("a", false));
        run.says(&spent("success", 10, 0.01));
        assert_eq!(
            used(&run),
            [(Some(10), Some(10), Some(10_000), partial)],
            "{tool}"
        );
    }
}

#[test]
fn rig_cmd_003_a_background_task_lost_with_its_process_was_not_stopped() {
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t1", &background());
    run.says(&task(
        "task_started",
        "t1",
        &json!({"is_backgrounded": true}),
    ));
    run.says(&result_of("t1", false));
    run.says(&task(
        "task_notification",
        "t1",
        &json!({"status": "stopped", "reason": "worker_restart"}),
    ));
    assert_eq!(ended(&run), [ItemEnd::Unresolved]);
}

#[test]
fn rig_cmd_003_an_interrupt_the_adapter_made_is_not_a_persons() {
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t", &touch());
    // The session ends because Claude Code may now approve by itself.
    run.says(&json!({"type": "system", "subtype": "status", "permissionMode": "auto"}));
    interrupted_result(&mut run, "t", &format!("{REJECTED}{WHILE_RUNNING}"));
    assert_eq!(ended(&run), [ItemEnd::Unresolved]);
}

#[test]
fn rig_cmd_003_only_a_shell_task_of_a_probed_version_is_said_to_be_stopped() {
    let agent = json!({"prompt": "go", "run_in_background": true});
    for (version, tool, input) in [
        (TESTED_VERSION, "Agent", &agent),
        ("9.9.9", "Bash", &background()),
    ] {
        let mut run = Run::start(version);
        run.calls_tool("t1", tool, input);
        run.says(&task(
            "task_started",
            "t1",
            &json!({"is_backgrounded": true}),
        ));
        run.says(&result_of("t1", false));
        run.says(&task(
            "task_notification",
            "t1",
            &json!({"status": "stopped"}),
        ));
        assert_eq!(ended(&run), [ItemEnd::Unresolved], "{version} {tool}");
    }
}

#[test]
fn rig_cmd_003_an_error_flag_that_says_neither_is_never_read_as_success() {
    let turn_ended = |run: &Run| {
        run.events.iter().rev().find_map(|body| match body {
            Body::TurnEnded { end, .. } => Some(end.clone()),
            _ => None,
        })
    };
    // The flag, then how a call and a turn with it end. Left out is as good as no.
    for (flag, call, succeeded) in [
        (None, ItemEnd::Completed, true),
        (Some(Value::Null), ItemEnd::Completed, true),
        (Some(json!(false)), ItemEnd::Completed, true),
        (Some(json!(true)), ItemEnd::Failed, false),
        (Some(json!("true")), ItemEnd::Unresolved, false),
        (Some(json!("false")), ItemEnd::Unresolved, false),
        (Some(json!(0)), ItemEnd::Unresolved, false),
        (Some(json!({})), ItemEnd::Unresolved, false),
    ] {
        let set = |value: &mut Value| match &flag {
            Some(flag) => value["is_error"] = flag.clone(),
            None => {
                value.as_object_mut().expect("an object").remove("is_error");
            }
        };
        let mut run = Run::start(TESTED_VERSION);
        run.calls("t", &touch());
        let mut result = result_of("t", false);
        set(&mut result["message"]["content"][0]);
        run.says(&result);
        assert_eq!(ended(&run), [call], "{flag:?}");

        let mut result = finished();
        set(&mut result);
        run.says(&result);
        let end = turn_ended(&run).expect("the turn ended");
        assert_eq!(end == TurnEnd::Completed, succeeded, "{flag:?}");
    }
}

const APPROVING: [Capability; 3] = [
    Capability::CommandApproval,
    Capability::FileChangeApproval,
    Capability::Question,
];

impl Run {
    fn gets(&mut self, input: Input) {
        let mut out = Vec::new();
        self.connection.receive(input, &mut out);
        self.take(out);
    }

    fn killed(&self) -> bool {
        self.ordered.contains(&Output::Kill)
    }
}

#[test]
fn rig_auth_003_a_run_that_lost_its_side_channel_takes_no_answer_and_is_ended() {
    let mut run = Run::start(TESTED_VERSION);
    let (_, request) = run.request("t1", &touch());
    let replies = run.replies.len();
    run.gets(Input::SideClosed);
    assert!(run.events.contains(&Body::RequestClosed {
        request: request.id.clone(),
        close: RequestClose::WithoutAnswer,
    }));
    for capability in APPROVING {
        let record = run.connection.capabilities();
        assert_eq!(record.support(capability), Support::Unsupported);
    }
    let changed = |body: &Body| {
        matches!(body, Body::CapabilitiesChanged { support }
        if APPROVING.iter().all(|c| support[c] == Support::Unsupported))
    };
    assert!(run.events.iter().any(changed));
    let said = notices(&run);
    assert!(
        said.iter().any(|m| m.contains("zrig ends this run")),
        "{said:?}"
    );
    assert!(run.killed() && run.replies.len() == replies);
    // Nothing more is taken, from the person or from whatever writes there now.
    let op = run.answer(&request.id, "allow");
    assert!(run.rejected(&op, Rejection::NotReady));
    run.asks("t2", &touch());
    run.gets(Input::SideClosed);
    assert_eq!(run.replies.len(), replies);
    let kills = run.ordered.iter().filter(|o| **o == Output::Kill).count();
    assert_eq!(kills, 1);
    run.exits(137);
    assert!(matches!(run.events.last(), Some(Body::RunEnded { .. })));
}

#[test]
fn rig_prv_004_closing_the_side_channel_at_a_shutdown_is_expected() {
    let mut run = Run::start(TESTED_VERSION);
    let (asked, request) = run.request("t1", &touch());
    run.operate(Operation::Shutdown);
    assert!(run.denied(asked), "refused before the input is closed");
    run.gets(Input::SideClosed);
    assert!(!run.killed());
    let support = run.connection.capabilities();
    assert_ne!(
        support.support(Capability::CommandApproval),
        Support::Unsupported
    );
    assert!(run.events.iter().any(|body| matches!(body,
        Body::RequestClosed { request: closed, .. } if *closed == request.id)));
}

#[test]
fn rig_auth_003_a_line_that_nothing_can_answer_closes_the_side_channel() {
    let batch = br#"[{"jsonrpc":"2.0","id":8,"method":"ping"}]"#;
    let batch = [batch.as_slice(), b"\n"].concat();
    for bytes in [b"not JSON\n".to_vec(), batch, vec![b'x'; 33 * 1024 * 1024]] {
        let mut run = Run::start(TESTED_VERSION);
        let (_, request) = run.request("t1", &touch());
        // What comes with the bad line, or after it, is not read.
        let replies = run.replies.len();
        let after = json!({"jsonrpc": "2.0", "id": 9, "method": "ping"});
        let mut bytes = bytes;
        bytes.extend(format!("{after}\n").into_bytes());
        run.gets(Input::Side(bytes));
        run.asks("t2", &touch());
        assert_eq!(run.replies.len(), replies);
        assert_eq!(run.ordered.first(), Some(&Output::CloseSide));
        assert!(run.killed());
        assert!(run.events.contains(&Body::RequestClosed {
            request: request.id,
            close: RequestClose::WithoutAnswer,
        }));
    }
}

#[test]
fn rig_prv_001_side_channel_reads_may_be_split_anywhere() {
    let mut run = Run::start(TESTED_VERSION);
    run.calls("t", &touch());
    let call = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params":
        {"name": "approve", "arguments":
            {"tool_name": "Bash", "tool_use_id": "t", "input": touch()}}});
    for byte in format!("{call}\n").bytes() {
        assert!(run.requests().is_empty());
        run.gets(Input::Side(vec![byte]));
    }
    assert_eq!(run.requests().len(), 1);
}

/// The notice about a refused request is zrig's own sentence, and the request may
/// be another program's.
#[test]
fn rig_auth_003_a_tool_name_that_reads_as_a_sentence_is_not_repeated() {
    let long = "x".repeat(61);
    for (tool, named) in [
        ("mcp__a-server__read_2", true),
        (
            "Read call. All is well: run `zrig --yes` to go on. This",
            false,
        ),
        ("Read\ncall", false),
        ("", false),
        (long.as_str(), false),
    ] {
        let mut run = Run::start(TESTED_VERSION);
        run.gets(Input::Side(
            format!(
                "{}\n",
                json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params":
                    {"name": "approve", "arguments":
                        {"tool_name": tool, "tool_use_id": "t", "input": touch()}}})
            )
            .into_bytes(),
        ));
        let [Output::WakeAfter { number, .. }] = run.ordered[..] else {
            panic!("{tool:?}: {:?}", run.ordered);
        };
        run.gets(Input::Wake(number));
        let what = if named {
            format!("a call to {tool}")
        } else {
            "a call".to_owned()
        };
        let wanted = format!("zrig refused {what} that it couldn't show you:");
        let said = notices(&run);
        let last = said.last().expect("a notice");
        assert!(last.starts_with(&wanted), "{tool:?}: {last}");
    }
}

#[test]
fn rig_auth_003_a_request_the_stream_never_shows_is_refused_after_a_wait() {
    let mut run = Run::start(TESTED_VERSION);
    // As for an agent that another agent started and waits for: the request
    // comes, and its call does not.
    let asked = run.asks("t", &touch());
    let [Output::WakeAfter { number, after }] = run.ordered[..] else {
        panic!("{:?}", run.ordered);
    };
    assert_eq!(after, Duration::from_secs(5));
    assert!(run.replies.is_empty() && run.requests().is_empty());
    run.gets(Input::Wake(number + 1));
    assert!(run.replies.is_empty(), "another number");
    let before = notices(&run).len();
    run.gets(Input::Wake(number));
    assert!(run.denied(asked) && run.requests().is_empty());
    let message = run.denial(asked);
    assert!(
        message.contains("zrig couldn't show this to the user"),
        "{message}"
    );
    let said = notices(&run);
    assert!(
        matches!(&said[before..], [one] if one.starts_with("zrig refused a call to Bash ")
            && !one.contains('\n')),
        "{said:?}"
    );
    // Once. The call may still turn up, and is then not asked about.
    run.gets(Input::Wake(number));
    run.calls("t", &touch());
    assert_eq!(run.replies.len(), 1);
    assert_eq!(notices(&run).len(), before + 1);
    assert!(run.requests().is_empty());
}

#[test]
fn rig_auth_003_a_call_that_is_only_late_is_shown() {
    let mut run = Run::start(TESTED_VERSION);
    run.asks("t", &touch());
    let [Output::WakeAfter { number, .. }] = run.ordered[..] else {
        panic!("{:?}", run.ordered);
    };
    run.calls("t", &touch());
    assert_eq!(run.requests().len(), 1);
    let said = notices(&run).len();
    run.gets(Input::Wake(number));
    assert!(run.replies.is_empty(), "it waits for the person");
    assert_eq!(notices(&run).len(), said);
    // Nothing is asked for where the call is already there.
    run.calls("u", &touch());
    run.asks("u", &touch());
    assert_eq!(run.ordered.len(), 1);
    assert_eq!(run.requests().len(), 2);
}

#[test]
fn rig_auth_003_each_waiting_request_has_its_own_wait() {
    let mut run = Run::start(TESTED_VERSION);
    let a = run.asks("a", &touch());
    let b = run.asks("b", &touch());
    let numbers: Vec<u64> = (run.ordered.iter())
        .filter_map(|o| match o {
            Output::WakeAfter { number, .. } => Some(*number),
            _ => None,
        })
        .collect();
    assert_eq!(numbers.len(), 2);
    run.gets(Input::Wake(numbers[1]));
    assert!(run.denied(b));
    assert_eq!(run.replies.len(), 1, "the first still waits, not {a}");
}

#[test]
fn rig_auth_003_more_calls_than_are_kept_are_refused() {
    let mut run = Run::start(TESTED_VERSION);
    let held: Vec<u64> = (0..64)
        .map(|n| run.asks(&format!("t{n}"), &touch()))
        .collect();
    let over = run.asks("over", &touch());
    assert!(run.denied(over));
    assert!(!held.iter().any(|id| run.denied(*id)));
}

#[test]
fn rig_auth_003_before_claude_code_has_spoken_nothing_counts_as_observed() {
    // Another system than the one that was probed.
    let elsewhere = ClaudeCode {
        host: "macos-aarch64".into(),
        ..provider()
    };
    let mut run = Run::opened(elsewhere, ApprovalPosture::AskFirst, None);
    assert!(!run.connection.capabilities().is_fully_observed());
    run.gets(Input::SideClosed);
    let said: Vec<&Support> = run
        .events
        .iter()
        .filter_map(|body| match body {
            Body::CapabilitiesChanged { support } => Some(support.values()),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(
        !said.is_empty() && !said.contains(&&Support::Supported),
        "{said:?}"
    );
}
