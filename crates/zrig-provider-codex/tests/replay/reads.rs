//! A session that reads by itself and asks before every edit.

use super::*;
use ApprovalPosture::{AskFirst, AskToEdit, ProviderDefault};
use zrig_provider_codex::READING_HOSTS;

/// Opens such a session with what Codex reports, and with a message that is waiting.
fn opens(codex: &Codex, version: &str, reply: &Value, check: i64) -> (Vec<Body>, Vec<Value>) {
    let open = OpenSession {
        cwd: "/work".into(),
        resume: None,
        approvals: AskToEdit,
        trusted_workspace: false,
    };
    let mut connection = codex.connect(RunId(1), &open);
    connection.start(&mut Vec::new());
    let text = "hello".into();
    operate(&mut *connection, "early", Operation::Submit { text });
    let agent = json!({"id": 1, "result": {"userAgent": format!("zrig/{version}")}});
    let (mut events, mut written) = feed(&mut *connection, &[agent]);
    for message in [reply.clone(), sandbox_check(json!({"exitCode": check}))] {
        let (more, sent) = feed_exactly(&mut *connection, &message);
        events.extend(more);
        written.extend(sent);
    }
    (events, written)
}

fn asks_for_a_turn(written: &[Value]) -> bool {
    written.iter().any(is_turn_start)
}

/// The person's own settings can say something else for each of these, and Codex does not
/// carry them over when a session goes on.
#[test]
fn rig_auth_003_it_names_every_setting_new_and_resumed() {
    for resume in [None, Some("thread-1")] {
        let mut connection = connect(1, resume, AskToEdit);
        connection.start(&mut Vec::new());
        let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
        let (_, written) = feed(&mut *connection, &[agent]);
        let params = &written.last().expect("a thread is opened")["params"];
        assert_eq!(params["approvalPolicy"], "on-request", "{params}");
        // Codex takes either this or the settings below, so none of those may come along.
        assert_eq!(params["sandbox"], Value::Null, "{params}");
        assert_eq!(params["approvalsReviewer"], "user", "{params}");
        let config = json!({
            "default_permissions": "zrig-reads",
            "projects": {"/work": {"trust_level": "untrusted"}},
            "agents": {"enabled": false},
        });
        assert_eq!(params["config"], config, "{params}");
    }
}

/// Codex carries the policy over, so a session that goes back to asking first has to name
/// it. A new one gets it from the setting of the project.
#[test]
fn rig_auth_003_a_session_that_goes_back_to_asking_first_says_so() {
    for (resume, policy) in [(None, Value::Null), (Some("thread-1"), json!("untrusted"))] {
        let mut connection = connect(1, resume, AskFirst);
        connection.start(&mut Vec::new());
        let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
        let (_, written) = feed(&mut *connection, &[agent]);
        let params = &written.last().expect("a thread is opened")["params"];
        assert_eq!(params["approvalPolicy"], policy, "{params}");
        assert_eq!(params["sandbox"], "workspace-write", "{params}");
    }
}

/// Whoever looks at the session later, or from a phone, did not see what `zrig` said before
/// the start. So each run in this mode says it once, before any turn, and no other run does.
#[test]
fn rig_auth_003_each_run_that_reads_by_itself_says_so() {
    let agent = || json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
    for mode in [AskFirst, AskToEdit, ApprovalPosture::ProviderDefault] {
        for resume in [None, Some("thread-1")] {
            let mut connection = connect(1, resume, mode);
            connection.start(&mut Vec::new());
            let text = "hello".into();
            operate(&mut *connection, "early", Operation::Submit { text });
            let (policy, sandbox) = match mode {
                AskToEdit => agreed(AskToEdit),
                _ => agreed(AskFirst),
            };
            let (events, _) = feed(&mut *connection, &[agent(), opened(policy, sandbox)]);
            let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
            assert!(events.iter().any(ready), "{mode:?} {resume:?}: {events:?}");
            let says = |body: &&Body| matches!(body, Body::Notice { message, .. } if message.contains("by itself"));
            let count = events.iter().filter(says).count();
            assert_eq!(count, usize::from(mode == AskToEdit), "{mode:?} {resume:?}");
        }
    }
}

/// A session up to the answer about its thread, with these MCP servers in the person's own
/// settings. Gives what Codex was asked for the thread, and what followed the answer.
fn with_servers(
    mode: ApprovalPosture,
    resume: Option<&str>,
    own: Value,
) -> (Box<dyn Connection>, Value, Vec<Body>, Vec<Value>) {
    let mut connection = connect(1, resume, mode);
    connection.start(&mut Vec::new());
    let text = "hello".into();
    operate(&mut *connection, "early", Operation::Submit { text });
    let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
    feed_only(&mut *connection, &agent);
    let [mut settings, features] = all_off();
    settings["result"]["config"]["mcp_servers"] = own;
    feed_only(&mut *connection, &settings);
    let (_, mut opens) = feed_only(&mut *connection, &features);
    assert_eq!(opens.len(), 1, "{opens:?}");
    let as_agreed = if mode == AskToEdit {
        AskToEdit
    } else {
        AskFirst
    };
    let (policy, sandbox) = agreed(as_agreed);
    let (events, written) = feed_only(&mut *connection, &opened(policy, sandbox));
    (connection, opens.remove(0), events, written)
}

/// Two that are on, also one with a dot in its name, and one that the person has off.
fn own_servers() -> Value {
    json!({"a.b": {"command": "own", "env": {"TOKEN": "SECRET"}},
        "c": {"url": "http://SECRET", "enabled": true},
        "d": {"command": "own", "enabled": false}})
}

/// An MCP server can run without asking and outside the sandbox. So wherever Codex reads by
/// itself each one is off, and no turn starts before Codex has said so about this thread.
#[test]
fn rig_auth_003_mcp_servers_are_off_where_codex_reads_by_itself() {
    for resume in [None, Some("thread-1")] {
        for mode in [AskToEdit, ProviderDefault] {
            let (mut connection, asked, events, written) =
                with_servers(mode, resume, own_servers());
            let off = json!({"enabled": false});
            assert_eq!(
                asked["params"]["config"]["mcp_servers"],
                json!({"a.b": off, "c": off, "d": off}),
                "{mode:?}"
            );
            assert!(events.is_empty() && connection.opening(), "{events:?}");
            let [question] = &written[..] else {
                panic!("{mode:?}: {written:?}")
            };
            assert!(is_servers_check(question), "{question}");
            assert_eq!(question["params"]["threadId"], "thread-1");
            // Nothing is open yet, for nobody.
            let stop = Operation::Interrupt {
                turn: "turn-1".into(),
            };
            let (events, _) = operate(&mut *connection, "stop", stop);
            assert!(
                matches!(events[..], [Body::OpRejected { .. }]),
                "{events:?}"
            );

            let answer = servers_off(&["a.b", "c", "d"]);
            let (events, written) = feed(&mut *connection, &[answer]);
            assert!(asks_for_a_turn(&written), "{mode:?}: {written:?}");
            assert!(!format!("{events:?}").contains("SECRET"), "{events:?}");
        }
        // Where it asks first, they stay as the person has them.
        let (connection, asked, _, written) = with_servers(AskFirst, resume, own_servers());
        assert!(connection.opening());
        assert_eq!(asked["params"]["config"]["mcp_servers"], Value::Null);
        assert!(!written.iter().any(is_servers_check), "{written:?}");
    }
}

#[test]
fn rig_auth_003_no_turn_starts_unless_every_mcp_server_is_off() {
    let good = servers_off(&["a.b", "c", "d"]);
    let mut answers = vec![
        json!({"id": "servers-check"}),
        json!({"id": "servers-check", "error": {"code": -32601, "message": "SECRET"}}),
        json!({"id": "servers-check", "result": {}}),
        json!({"id": "servers-check", "result": {"data": "SECRET"}}),
    ];
    let mut more = good.clone();
    more["result"]["nextCursor"] = json!("SECRET");
    answers.push(more);
    // One that zrig didn't name counts as well.
    let mut other = good.clone();
    let all = other["result"]["data"].as_array_mut().expect("a list");
    all.push(json!({"name": "SECRET", "runtimeStatus": "ready", "tools": {}}));
    answers.push(other);
    for at in 0..3 {
        for status in [json!("ready"), json!("starting"), Value::Null] {
            let mut answer = good.clone();
            answer["result"]["data"][at]["runtimeStatus"] = status;
            answers.push(answer);
        }
        for tools in [json!({"SECRET": {}}), Value::Null] {
            let mut answer = good.clone();
            answer["result"]["data"][at]["tools"] = tools;
            answers.push(answer);
        }
    }
    for mode in [AskToEdit, ProviderDefault] {
        for answer in &answers {
            let (mut connection, ..) = with_servers(mode, None, own_servers());
            let mut out = Vec::new();
            let bytes = format!("{answer}\n").into_bytes();
            connection.receive(Input::Stdout(bytes), &mut out);
            assert!(!connection.opening(), "{answer}");
            assert!(out.contains(&Output::CloseInput), "{answer}");
            assert!(!format!("{out:?}").contains("SECRET"), "{out:?}");
            let (events, written) = split(out);
            assert!(written.is_empty(), "{answer}: {written:?}");
            let says = |body: &Body| {
                matches!(body, Body::Notice { level: Level::Warning, message }
                    if message.contains("could not make sure that your MCP servers are off")
                        && message.contains("`zrig --mode edits`"))
            };
            assert!(events.iter().any(says), "{answer}: {events:?}");
        }
    }
}

/// On a Mac a command sees more than files, and the session has to say that too.
#[test]
fn rig_auth_003_a_session_says_where_commands_see_other_programs() {
    for (host, sees) in [("linux-aarch64", false), ("macos-aarch64", true)] {
        let codex = Codex {
            host: host.into(),
            ..codex()
        };
        let reply = opened("on-request", "readOnly");
        let (mut events, _) = opens(&codex, TESTED_VERSION, &reply, 0);
        events.retain(|body| {
            matches!(body, Body::Notice { message, .. }
                if message.starts_with("Codex reads files and pictures by itself"))
        });
        let [Body::Notice { message, .. }] = &events[..] else {
            panic!("{host}: {events:?}");
        };
        assert_eq!(
            message.contains("command lines and variables"),
            sees,
            "{message}"
        );
    }
}

/// A session that isn't at this computer's terminal shows only what the adapter says.
#[test]
fn rig_auth_003_a_session_says_what_its_mcp_servers_may_do() {
    let one = json!({"a": {"command": "own"}});
    let none_on = json!({"a": {"command": "own", "enabled": false}});
    for (own, reads, asks) in [
        (own_servers(), Some("Your 2 MCP servers are off"), true),
        (one, Some("Your MCP server is off"), true),
        (none_on, None, false),
        (json!({}), None, false),
        (Value::Null, None, false),
    ] {
        for mode in [AskToEdit, AskFirst] {
            let (mut connection, _, mut events, written) = with_servers(mode, None, own.clone());
            if written.iter().any(is_servers_check) {
                events.extend(feed_only(&mut *connection, &servers_off(&["a"])).0);
            }
            let starts = sandbox_check(json!({"exitCode": 0}));
            events.extend(feed_only(&mut *connection, &starts).0);
            let mut about = events.iter().filter_map(|body| match body {
                Body::Notice { message, .. } if message.contains("MCP") => Some(message),
                _ => None,
            });
            let expected = match mode {
                AskToEdit => reads,
                _ => asks.then_some("can run without asking you"),
            };
            let said = about.next();
            assert_eq!(
                said.is_some(),
                expected.is_some(),
                "{mode:?} {own}: {said:?}"
            );
            let fits = said.is_none_or(|said| said.contains(expected.unwrap_or_default()));
            assert!(fits, "{mode:?} {own}: {said:?}");
            assert_eq!(about.next(), None);
        }
    }
}

/// Neither mode opens with the settings of the other, so none turns into the other.
#[test]
fn rig_auth_003_each_mode_opens_only_with_its_own_settings() {
    let policies = ["untrusted", "on-request", "never", "on-failure"];
    let sandboxes = [
        "readOnly",
        "workspaceWrite",
        "dangerFullAccess",
        "externalSandbox",
    ];
    let agent = || json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
    for mode in [AskFirst, AskToEdit] {
        for resume in [None, Some("thread-1")] {
            for policy in policies {
                for sandbox in sandboxes {
                    let mut connection = connect(1, resume, mode);
                    connection.start(&mut Vec::new());
                    let mut reply = opened(policy, sandbox);
                    // Always the right one, so that only the other two can be the reason.
                    reply["result"]["activePermissionProfile"] = json!({"id": "zrig-reads"});
                    let (events, _) = feed(&mut *connection, &[agent(), reply]);
                    let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
                    let expected = (policy, sandbox) == agreed(mode);
                    let label = format!("{mode:?} {resume:?} {policy} {sandbox}: {events:?}");
                    assert_eq!(events.iter().any(ready), expected, "{label}");
                    let closed = |body: &Body| {
                        matches!(body, Body::Notice { level: Level::Warning, message }
                            if message.contains("session was closed"))
                    };
                    assert_eq!(events.iter().any(closed), !expected, "{label}");
                }
            }
        }
    }
}

/// Commands run without asking here, so all that would hold them has to be known.
#[test]
fn rig_auth_003_no_turn_starts_unless_the_sandbox_is_known_to_hold() {
    let reply = |network: Value| {
        let mut reply = opened("on-request", "readOnly");
        reply["result"]["sandbox"]["networkAccess"] = network;
        reply
    };
    let elsewhere = |host: &str| Codex {
        host: host.into(),
        ..codex()
    };
    let known = opens(&codex(), TESTED_VERSION, &reply(json!(false)), 0);
    assert!(asks_for_a_turn(&known.1), "{known:?}");
    let ready = |body: &Body| match body {
        Body::SessionReady { sandbox, .. } => Some(*sandbox),
        _ => None,
    };
    assert_eq!(known.0.iter().find_map(ready), Some(Sandbox::Active));

    for (codex, version, reply, check, why) in [
        (codex(), "0.180.0", reply(json!(false)), 0, "Codex 0.180.0"),
        (
            elsewhere("linux-x86_64"),
            TESTED_VERSION,
            reply(json!(false)),
            0,
            "on linux-x86_64",
        ),
        (
            codex(),
            TESTED_VERSION,
            reply(json!(true)),
            0,
            "use the network",
        ),
        (
            codex(),
            TESTED_VERSION,
            reply(Value::Null),
            0,
            "did not say whether",
        ),
        (
            codex(),
            TESTED_VERSION,
            reply(json!(false)),
            1,
            "`zrig --mode edits`",
        ),
    ] {
        let (events, written) = opens(&codex, version, &reply, check);
        assert!(!asks_for_a_turn(&written), "{why}: {written:?}");
        assert_eq!(events.iter().find_map(ready), None, "{why}: {events:?}");
        let said = |body: &Body| {
            matches!(body, Body::Notice { level: Level::Warning, message }
                if message.contains(why) && closes(message)
                    && message.contains("`zrig --mode edits`"))
        };
        assert!(events.iter().any(said), "{why}: {events:?}");
        let unsent = |body: &Body| matches!(body, Body::OpRejected { op, .. } if op.0 == "early");
        assert!(events.iter().any(unsent), "{why}: {events:?}");
    }
}

fn reading() -> Box<dyn Connection> {
    running_as(1, TESTED_VERSION, AskToEdit, "on-request", "readOnly")
}

/// If Codex asks about a command here, it is to get out of the sandbox, whether it says so
/// or not.
#[test]
fn rig_auth_003_only_an_edit_can_be_allowed() {
    for extra in [
        json!({}),
        json!({"kind": "command", "commandActions": [{"type": "unknown", "command": "make"}]}),
        json!({"reason": "to write a file"}),
    ] {
        let found = access(&mut *reading(), extra.clone());
        assert_eq!(found, Access::Unknown, "{extra}");
    }
    for extra in [
        json!({"additionalPermissions": {"network": {"enabled": true}}}),
        json!({"networkApprovalContext": {"host": "example.com", "protocol": "https"}}),
        json!({"approvalId": "sandbox-retry:1"}),
    ] {
        let found = access(&mut *reading(), extra.clone());
        assert_eq!(found, Access::Expands, "{extra}");
    }

    let edit = |path: &str, extra: Value| {
        let mut request = file_request();
        for (key, value) in extra.as_object().expect("an object") {
            request["params"][key] = value.clone();
        }
        let change = json!([{"path": path, "kind": {"type": "add"}, "diff": "x"}]);
        let (events, _) = feed(&mut *reading(), &[file_item(change), request]);
        match events.last() {
            Some(Body::RequestOpened(request)) => {
                request.approval().expect("approval").access.clone()
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(edit("/work/a", json!({})), within());
    for path in [
        "/a",
        "/work",
        "/work/../a",
        "/work/.git/hooks/a",
        "/work/.env",
        "a",
    ] {
        assert_eq!(edit(path, json!({})), Access::Unknown, "{path}");
    }
    let reason = json!({"reason": "Why not?"});
    assert_eq!(edit("/work/a", reason), Access::Unknown);
    let grant = json!({"grantRoot": "/work"});
    assert_eq!(edit("/work/a", grant), Access::Expands);
}

/// The person agreed to these limits and no others.
#[test]
fn rig_auth_003_a_change_of_its_limits_ends_the_session() {
    for (policy, sandbox, network) in [
        ("never", "readOnly", false),
        ("untrusted", "readOnly", false),
        ("on-request", "workspaceWrite", false),
        ("on-request", "dangerFullAccess", false),
        ("on-request", "readOnly", true),
    ] {
        let changed = json!({"method": "thread/settings/updated", "params":
            {"threadId": "thread-1", "threadSettings": {"approvalPolicy": policy,
                "approvalsReviewer": "user", "cwd": "/work",
                "sandboxPolicy": {"type": sandbox, "networkAccess": network},
                "activePermissionProfile": {"id": "zrig-reads"}}}});
        let mut connection = reading();
        let mut out = Vec::new();
        connection.receive(Input::Stdout(format!("{changed}\n").into_bytes()), &mut out);
        let label = format!("{policy} {sandbox} {network}");
        assert_eq!(out.last(), Some(&Output::CloseInput), "{label}");
    }
}

/// A refused edit was never begun, because Codex asked first. One that it made without a
/// request is named, and so is one whose path leads elsewhere afterwards.
#[test]
fn rig_auth_003_an_edit_without_a_request_is_named_here_too() {
    let change = || json!([{"path": "/work/a", "kind": {"type": "add"}, "diff": "x"}]);
    let done = |status: &str| {
        let mut item = file_item(change());
        item["method"] = json!("item/completed");
        item["params"]["item"]["status"] = json!(status);
        item
    };
    let ends = |events: &[Body]| {
        let end = |body: &Body| match body {
            Body::ItemEnded { end, .. } => Some(*end),
            _ => None,
        };
        events.iter().find_map(end)
    };
    let mut connection = reading();
    feed(&mut *connection, &[file_item(change()), file_request()]);
    operate(
        &mut *connection,
        "no",
        Operation::Withdraw {
            request: "1-1".into(),
        },
    );
    let (events, _) = feed(&mut *connection, &[done("declined")]);
    assert_eq!(ends(&events), Some(ItemEnd::NotRun), "{events:?}");

    let (events, _) = feed(&mut *reading(), &[file_item(change()), done("completed")]);
    let named = |body: &Body| {
        matches!(body, Body::Notice { message, .. }
            if message.contains("without asking you: "))
    };
    assert!(events.iter().any(named), "{events:?}");
}

/// Other systems keep the old mode. Nobody offers one that the adapter doesn't name.
#[test]
fn rig_auth_003_it_runs_only_where_its_sandbox_was_checked() {
    let on = |host: &str, mode| {
        let codex = Codex {
            host: host.into(),
            ..codex()
        };
        codex.can_run(mode)
    };
    for host in [
        "linux-aarch64",
        "linux-x86_64",
        "macos-aarch64",
        "windows-x86_64",
        "?",
    ] {
        assert_eq!(on(host, AskToEdit), READING_HOSTS.contains(&host), "{host}");
        assert!(on(host, AskFirst), "{host}");
        assert!(!on(host, ProviderDefault), "{host}");
    }
    // Elsewhere the session would close before its first turn.
    assert!(READING_HOSTS.iter().all(|host| TESTED_HOSTS.contains(host)));
}

/// Codex reads outside the project too, so what is private has to be out of its reach. It
/// is told so on the command line, because that also holds for the test command.
#[test]
fn rig_auth_003_what_is_private_is_named_when_codex_starts() {
    let args = |private: &[&str], approvals| {
        let codex = Codex {
            private: private.iter().map(PathBuf::from).collect(),
            ..codex()
        };
        let open = OpenSession {
            cwd: "/work".into(),
            resume: None,
            approvals,
            trusted_workspace: false,
        };
        let launch = codex.launch(&open, None).expect("a program");
        let args = launch.args.iter();
        args.map(|arg| arg.to_str().expect("UTF-8").to_owned())
            .collect::<Vec<_>>()
    };
    let plain = args(&["/state"], AskFirst);
    assert!(!plain.concat().contains("/state"), "{plain:?}");
    assert_eq!(args(&["/state"], ProviderDefault), plain);
    let given = args(&["/state", "/a \"b\"\\c"], AskToEdit);
    assert_eq!(given[..plain.len()], plain);
    assert_eq!(
        given[plain.len()..],
        [
            "-c",
            r#"default_permissions="zrig-reads""#,
            "-c",
            r#"permissions.zrig-reads={extends=":read-only",network={enabled=false},filesystem={"/state"="deny","/a \"b\"\\c"="deny"}}"#,
        ]
    );
}

/// Without one of these the logs of other sessions could go to the provider.
#[test]
fn rig_auth_003_no_turn_starts_unless_what_is_private_is_out_of_reach() {
    let hides = |private: Vec<PathBuf>| Codex { private, ..codex() };
    let reply = || opened("on-request", "readOnly");
    let known = opens(&codex(), TESTED_VERSION, &reply(), 0);
    assert!(asks_for_a_turn(&known.1), "{known:?}");
    let check = known.1.iter().find(|message| is_sandbox_check(message));
    let params = &check.expect("a check")["params"];
    // The sandbox that the process was started with. Another one would show nothing.
    assert_eq!(params["sandboxPolicy"], Value::Null, "{params}");
    assert_eq!(params["command"][3], "/work", "{params}");
    assert_eq!(params["command"][4], json!(private()), "{params}");

    let mut cases = vec![
        ("nothing named", vec![], "keep it away"),
        (
            "gone",
            vec![private(), private().join("gone")],
            "keep it away",
        ),
        (
            "not the real path",
            vec![private().join("../private")],
            "keep it away",
        ),
    ];
    if cfg!(unix) {
        cases.push(("the project is in it", vec!["/".into()], "keep it away"));
    }
    for (label, private, why) in cases {
        let (events, written) = opens(&hides(private), TESTED_VERSION, &reply(), 0);
        assert!(!asks_for_a_turn(&written), "{label}: {written:?}");
        assert!(warns(&events, why), "{label}: {events:?}");
    }
    let (events, written) = opens(&codex(), TESTED_VERSION, &reply(), 3);
    assert!(!asks_for_a_turn(&written), "{written:?}");
    assert!(warns(&events, "could open zrig's own files"), "{events:?}");
}

/// Only the exit code 0 says that each place was closed. What the command prints does not
/// count, because Codex can leave out a part of it.
#[test]
fn rig_auth_003_a_missing_answer_does_not_mean_closed() {
    for result in [
        json!({"result": {}}),
        json!({"result": {"exitCode": null, "stdout": "", "stderr": ""}}),
        json!({"result": {"exitCode": "0"}}),
        json!({"result": {"exitCode": 124, "stdout": "", "stderr": ""}}),
        json!({"result": {"exitCode": 2, "stderr": "Permission denied"}}),
        json!({"error": {"code": -32600, "message": "no"}}),
    ] {
        let mut connection = connect(1, None, AskToEdit);
        connection.start(&mut Vec::new());
        let text = "hello".into();
        operate(&mut *connection, "early", Operation::Submit { text });
        let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
        feed(&mut *connection, &[agent]);
        feed_exactly(&mut *connection, &opened("on-request", "readOnly"));
        let mut answer = result.clone();
        answer["id"] = json!("sandbox-check");
        let (events, written) = feed_exactly(&mut *connection, &answer);
        assert!(!asks_for_a_turn(&written), "{result}: {written:?}");
        assert!(
            warns(&events, "`zrig --mode edits`"),
            "{result}: {events:?}"
        );
    }
}

/// The command itself, here without a sandbox. A place that is gone fails to open, as a
/// closed one does.
#[cfg(unix)]
#[test]
fn rig_auth_003_the_check_finds_each_place_that_opens() {
    let folder = private();
    let file = folder.join("file");
    fs::write(&file, "").expect("file");
    let gone = |name: &str| folder.join(name);
    let runs = |project: &std::path::Path, private: Vec<PathBuf>| {
        let mut params = {
            let codex = Codex { private, ..codex() };
            let (_, written) = opens(&codex, TESTED_VERSION, &opened("on-request", "readOnly"), 0);
            let check = written.into_iter().find(is_sandbox_check);
            check.expect("a check")["params"]["command"].take()
        };
        params[3] = json!(project);
        let command = params.as_array().expect("a command").iter();
        let command: Vec<_> = command.map(|part| part.as_str().expect("text")).collect();
        let ran = std::process::Command::new(command[0])
            .args(&command[1..])
            .output();
        let ran = ran.expect("sh");
        assert!(ran.stdout.is_empty(), "{ran:?}");
        ran.status.code()
    };
    let closed = || vec![gone("one"), gone("two")];
    assert_eq!(runs(&folder, closed()), Some(0));
    for open in [folder.clone(), file.clone()] {
        for at in 0..=2 {
            let mut private = closed();
            private.insert(at, open.clone());
            assert_eq!(runs(&folder, private), Some(3), "{open:?} {at}");
        }
    }
    // Then nothing works, and a place that doesn't open shows nothing.
    assert_eq!(runs(&gone("project"), closed()), Some(1));
}

/// Whether a warning says that no turn will start in this session.
fn closes(message: &str) -> bool {
    message.contains("before the first turn") || message.contains("didn't start it in this mode")
}

fn warns(events: &[Body], part: &str) -> bool {
    let warning = |body: &Body| {
        matches!(body, Body::Notice { level: Level::Warning, message }
            if message.contains(part) && closes(message))
    };
    events.iter().any(warning)
}

/// A session that goes on can have other settings than the process. Then the test command
/// shows nothing, so Codex has to name them, and to keep them.
#[test]
fn rig_auth_003_the_session_has_the_settings_that_hide_what_is_private() {
    for name in [
        Value::Null,
        json!({"id": ":read-only"}),
        json!({"id": "own"}),
    ] {
        let mut reply = opened("on-request", "readOnly");
        reply["result"]["activePermissionProfile"] = name.clone();
        let (events, written) = opens(&codex(), TESTED_VERSION, &reply, 0);
        assert!(!asks_for_a_turn(&written), "{name}: {written:?}");
        let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
        assert!(!events.iter().any(ready), "{name}: {events:?}");

        let settings = |profile: &Value| {
            json!({"method": "thread/settings/updated", "params":
                {"threadId": "thread-1", "threadSettings": {"approvalPolicy": "on-request",
                    "approvalsReviewer": "user", "cwd": "/work",
                    "sandboxPolicy": {"type": "readOnly", "networkAccess": false},
                    "activePermissionProfile": profile}}})
        };
        let mut connection = reading();
        for (profile, closes) in [(json!({"id": "zrig-reads"}), false), (name.clone(), true)] {
            let mut out = Vec::new();
            let message = format!("{}\n", settings(&profile));
            connection.receive(Input::Stdout(message.into_bytes()), &mut out);
            let closed = out.last() == Some(&Output::CloseInput);
            assert_eq!(closed, closes, "{profile}: {out:?}");
        }
    }
}
