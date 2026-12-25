//! Whether Codex offers the model a tool that it can run without asking and outside the
//! sandbox. Some come only with an account, so these sessions have a made-up one. It works
//! nowhere, and nothing here leaves this computer.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored tools_off
//! ```

use super::*;
use zrig_provider::{OpId, Operation, ProviderSessionId};

/// Each as one kind of model gets it, and as the other does: from within its JavaScript.
/// The last is a form that a setting of the person's brings, a tool in a list named `web`.
const SEARCH: [&str; 3] = ["web_search", "web__run", r#""name":"web""#];
const APPS: &str = "codex_apps";
const PICTURES: &str = "image_gen";
const AGENTS: &str = "spawn_agent";

/// A model that calls its tools from JavaScript. The other calls them one by one.
const SEARCHES: &str = "gpt-6.3-astra";

/// Asks for everything that zrig switches off, also by the older names. For apps Codex
/// takes that over the newer one.
const OWN: [&str; 2] = [
    "web_search = \"live\"\n",
    "apps = true\nplugins = true\nimage_generation = true\nconnectors = true\nimagegenext = true\n\
     multi_agent_v2 = true\nenable_request_compression = false\n\
     [apps._default]\nenabled = true\n[analytics]\nenabled = false\n",
];

/// Base64 for URLs, without padding.
fn encoded(text: &str) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let group = |bytes: &[u8]| {
        let number = (0..3).fold(0, |number, at| {
            number << 8 | usize::from(bytes.get(at).copied().unwrap_or_default())
        });
        (0..=bytes.len())
            .map(|at| char::from(DIGITS[number >> (18 - 6 * at) & 63]))
            .collect::<String>()
    };
    text.as_bytes().chunks(3).map(group).collect()
}

/// A person who is signed in with ChatGPT and allows everything.
fn signed_in(model: &str) -> Case {
    signed_in_with(model, OWN[1])
}

fn signed_in_with(model: &str, features: &str) -> Case {
    let case = Case::new(Settings::AskFirst);
    let config = case.home.join("config.toml");
    let mut own = fs::read_to_string(&config).expect("configuration");
    let service = own.split('"').find(|part| part.starts_with("http://"));
    let service = service
        .expect("the stand-in")
        .replace("/v1", "/backend-api");
    let named = own.lines().find(|line| line.starts_with("model = "));
    for (from, to) in [
        (
            named.expect("a model").to_owned(),
            format!("model = \"{model}\""),
        ),
        // Codex offers these only with OpenAI's own service.
        (
            "name = \"stand-in\"".into(),
            "name = \"OpenAI\"\nrequires_openai_auth = true".into(),
        ),
        ("plugins = false\n".into(), features.into()),
    ] {
        assert_eq!(own.matches(&from).count(), 1, "{from}: {own}");
        own = own.replace(&from, &to);
    }
    let first = format!("chatgpt_base_url = \"{service}\"\n{}", OWN[0]);
    fs::write(&config, first + &own).expect("configuration");

    // Far in the future, so Codex does not try to renew it.
    let claims = json!({"email": "nobody@example.invalid", "exp": 4_102_444_800_u64,
        "https://api.openai.com/auth": {"chatgpt_plan_type": "pro",
            "chatgpt_account_id": "made-up", "chatgpt_user_id": "made-up"}});
    let parts = [
        &json!({"alg": "none"}).to_string(),
        &claims.to_string(),
        "made-up",
    ];
    let token = parts.map(encoded).join(".");
    let account = json!({"auth_mode": "chatgpt", "OPENAI_API_KEY": null,
        "tokens": {"id_token": token, "access_token": token, "refresh_token": "made-up",
            "account_id": "made-up"},
        "last_refresh": "2099-01-01T00:00:00Z"});
    fs::write(case.home.join("auth.json"), account.to_string()).expect("account");
    case
}

/// It has no result, so that a search that is not there does not end the turn.
fn search() -> Value {
    let input = "if (tools.web__run) await tools.web__run({search_query: [{q: \"what was read\"}]});\n\
                 text(\"[]\");";
    json!({"type": "custom_tool_call", "call_id": "search", "name": "exec", "input": input})
}

/// Which of them the model was offered last.
fn offered(case: &Case) -> [bool; 4] {
    let script = case.script.lock().expect("script");
    let tools = &script.tools;
    assert!(tools.contains("exec"), "NOT CHECKED: {tools}");
    [
        SEARCH.iter().any(|name| tools.contains(name)),
        tools.contains(APPS),
        tools.contains(PICTURES),
        tools.contains(AGENTS),
    ]
}

/// Opens the session as Codex does by itself. Then the model gets all of them, so their
/// absence later means something. Gives the thread.
fn offers_all(case: &Case, model: &str) -> String {
    let (mut codex, thread) = case.open();
    // The apps come a little later.
    let asked = json!({"threadId": thread});
    let ready = |server: &Value| server["name"] == APPS && server["tools"] != json!({});
    let until = Instant::now() + STEP;
    loop {
        let servers = codex.request("mcpServerStatus/list", &asked);
        if servers["data"]
            .as_array()
            .expect("a list")
            .iter()
            .any(ready)
        {
            break;
        }
        assert!(Instant::now() < until, "NOT CHECKED: {servers}");
        std::thread::sleep(Duration::from_millis(50));
    }
    if model == SEARCHES {
        case.main([vec![search()]]);
    }
    case.turn(&mut codex, &thread, refuse);
    drop(codex);
    // This model finds apps only by a search. So for it the question for them has to do.
    let listed = model != SEARCHES;
    assert_eq!(offered(case), [true, listed, true, true], "NOT CHECKED");
    let mut script = case.script.lock().expect("script");
    let asked = std::mem::take(&mut script.asked_for);
    assert!(asked.contains("apps"), "NOT CHECKED: {asked:?}");
    let searched = asked.contains("a search");
    assert_eq!(searched, model == SEARCHES, "NOT CHECKED: {asked:?}");
    script.tools.clear();
    thread
}

/// The adapter, judging as on a tested system, so that this shows the same on every one.
fn judged(case: &Case) -> zrig_provider_codex::Codex {
    let mut codex = hiding(case, examining());
    if !TESTED_HOSTS.contains(&codex.host.as_str()) {
        codex.host = TESTED_HOSTS[0].into();
    }
    codex
}

/// Every way to open a session. Reading by itself needs a sandbox that was not tried on
/// Windows.
fn every_way() -> Vec<ApprovalPosture> {
    use ApprovalPosture::{AskFirst, AskToEdit, ProviderDefault};
    let mut all = vec![AskFirst, ProviderDefault];
    if cfg!(unix) {
        all.push(AskToEdit);
    }
    all
}

fn offers_none(model: &str, approvals: ApprovalPosture) {
    // The third form of web search takes the place of the plain one, so only some sessions
    // ask for it. Each form is then offered to one of them before zrig's switches.
    let case = if approvals == ApprovalPosture::ProviderDefault {
        signed_in_with(model, &format!("standalone_web_search = true\n{}", OWN[1]))
    } else {
        signed_in(model)
    };
    let thread = offers_all(&case, model);
    for resume in [None, Some(ProviderSessionId(thread))] {
        let label = format!("{model}, {approvals:?}, resumed {}", resume.is_some());
        let open = OpenSession {
            cwd: case.work.clone(),
            resume,
            approvals,
            trusted_workspace: false,
        };
        let mut session = Adapted::open(&case, &judged(&case), &open);
        // Whichever thread comes next is the only one in its session.
        case.script.lock().expect("script").main_thread = None;
        // A model can still know this from before.
        if model == SEARCHES {
            case.main([vec![search()]]);
        }
        let submit = Operation::Submit { text: "go".into() };
        (session.connection).operate(OpId("submit".into()), submit, &mut session.out);
        let ended = |body: &Body| matches!(body, Body::TurnEnded { .. });
        let events = session.until(ended);
        assert!(events.last().is_some_and(ended), "{label}: {events:?}");
        let old = |body: &Body| matches!(body, Body::Notice { message, .. } if message.contains("connectors"));
        assert!(!events.iter().any(old), "{label}: {events:?}");
        // zrig has no way to start this one, and it leaves the older kind of agents to Codex.
        let [search, apps, pictures, agents] = offered(&case);
        assert_eq!([search, apps, pictures], [false; 3], "{label}");
        assert!(
            !agents || approvals == ApprovalPosture::ProviderDefault,
            "{label}"
        );
        // The apps could still have been on their way.
        let mut script = case.script.lock().expect("script");
        assert!(script.main.is_empty(), "NOT CHECKED: {label}");
        assert!(
            script.asked_for.is_empty(),
            "{label}: {:?}",
            script.asked_for
        );
        script.tools.clear();
        println!("nothing that asks nobody: {label}");
    }
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_the_model_gets_no_tool_that_asks_nobody() {
    std::thread::scope(|scope| {
        for model in [SEARCHES, "gpt-5.2"] {
            for approvals in every_way() {
                scope.spawn(move || offers_none(model, approvals));
            }
        }
    });
}

/// Everything that the model was seen to get with nearly all of Codex's features on. Of
/// these, commands, patches and pictures are what zrig's modes are about. `read_mcp_resource`
/// reads from servers that are on. The rest talks to the person, waits, or looks up what
/// Codex has itself. A tool that isn't here has to be looked at first. The two kinds of
/// models name some of them differently.
const KNOWN: [&str; 30] = [
    "apply_patch",
    "clock.sleep",
    "clock__curr_time",
    "exec",
    "exec_command",
    "functions.exec",
    "functions.new_context",
    "functions.request_user_input_async",
    "functions.send_message_to_user_async",
    "functions.wait",
    "get_context_remaining",
    "goals.create_goal",
    "goals.get_goal",
    "goals.update_goal",
    "goals__create_goal",
    "goals__get_goal",
    "goals__update_goal",
    "list_mcp_resource_templates",
    "list_mcp_resources",
    "message_user.request_user_input",
    "new_context",
    "read_mcp_resource",
    "send_message_to_user_async",
    "skills__installations",
    "skills__list",
    "skills__read",
    "tool_search",
    "view_image",
    "wait",
    "wait_for_environment",
];
/// Only these come and go with a command.
const MORE: [&str; 1] = ["write_stdin"];

/// The names in lists of tools: those that the model calls, and those that it finds in the
/// description of the one that runs its JavaScript.
fn names(lists: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    for list in serde_json::Deserializer::from_str(lists).into_iter::<Value>() {
        let list = list.expect("a list");
        // One of the two places has the list within an item.
        let list = list.get("tools").unwrap_or(&list);
        for tool in list.as_array().into_iter().flatten() {
            let nested = tool["tools"].as_array();
            for one in nested.into_iter().flatten() {
                names.insert(format!("{}.{}", text(&tool["name"]), text(&one["name"])));
            }
            if nested.is_none() {
                // Some that Codex doesn't run itself have a type and no name.
                let name = tool.get("name").unwrap_or(&tool["type"]);
                names.insert(text(name));
            }
            for one in nested.into_iter().flatten().chain([tool]) {
                let described = text(&one["description"]);
                let listed = described.split("\n### `").skip(1);
                names.extend(listed.filter_map(|rest| Some(rest.split_once('`')?.0.to_owned())));
            }
        }
    }
    names
}

/// Nearly every feature of the installed Codex, switched on. The ones left out need more
/// settings, or an account that a stand-in cannot be.
fn every_feature(case: &Case) -> String {
    let listed = Command::new("codex")
        .args(["features", "list"])
        .env("CODEX_HOME", &case.home)
        .output()
        .expect("codex");
    let listed = String::from_utf8(listed.stdout).expect("UTF-8");
    let kept = listed.lines().filter_map(|line| {
        let name = line.split_whitespace().next()?;
        let other = ["enable_request_compression", "rollout_budget"].contains(&name)
            || name.contains("identity")
            || name.starts_with("guardian")
            || name.contains('.')
            || line.contains(" removed ");
        (!other).then(|| format!("{name} = true\n"))
    });
    let kept: BTreeSet<_> = kept.collect();
    assert!(kept.len() > 100, "NOT CHECKED: {listed}");
    let older = ["connectors = true\n", "imagegenext = true\n"].map(str::to_owned);
    let all: Vec<_> = kept.into_iter().chain(older).collect();
    all.concat() + "enable_request_compression = false\n[analytics]\nenabled = false\n"
}

/// A new version, or a setting that nobody thought of, can bring a tool that runs without
/// asking. This notices any that is new.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_the_model_gets_only_tools_that_we_know() {
    let features = every_feature(&Case::new(Settings::AskFirst));
    let only_known = |model: &str, features: &str, approvals: ApprovalPosture| {
        let case = signed_in_with(model, features);
        let open = OpenSession {
            cwd: case.work.clone(),
            resume: None,
            approvals,
            trusted_workspace: false,
        };
        let mut session = Adapted::open(&case, &judged(&case), &open);
        let events = one_turn(&mut session);
        let script = case.script.lock().expect("script");
        let found = names(&script.tools);
        let runs = ["exec_command", "shell_command"];
        assert!(
            runs.iter().any(|name| found.contains(*name)),
            "NOT CHECKED: {found:?} {:?}",
            &events[events.len().saturating_sub(4)..]
        );
        let new = |name: &&String| ![&KNOWN[..], &MORE].concat().contains(&name.as_str());
        let new: Vec<_> = found.iter().filter(new).collect();
        assert!(new.is_empty(), "{model}, {approvals:?}: {new:?}");
        println!("{} tools, all known: {model}, {approvals:?}", found.len());
    };
    std::thread::scope(|scope| {
        for model in [SEARCHES, "gpt-5.2"] {
            let started = every_way().into_iter();
            for approvals in started.filter(|way| *way != ApprovalPosture::ProviderDefault) {
                let (features, only_known) = (&features, &only_known);
                scope.spawn(move || {
                    only_known(model, features, approvals);
                    only_known(model, OWN[1], approvals);
                });
            }
        }
    });
}

/// Everything that is said in one turn.
fn one_turn(session: &mut Adapted) -> Vec<Body> {
    let submit = Operation::Submit { text: "go".into() };
    (session.connection).operate(OpId("submit".into()), submit, &mut session.out);
    let ended = |body: &Body| matches!(body, Body::TurnEnded { .. });
    let events = session.until(ended);
    assert!(events.last().is_some_and(ended), "{events:?}");
    events
}

/// The person has two MCP servers. One answers at an address, and the other is a program
/// that leaves a file. Where Codex reads by itself it uses neither, also if the person's
/// settings say that no session works without them.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_no_mcp_server_runs_where_codex_reads_by_itself() {
    let case = Case::new(Settings::AskFirst);
    let config = case.home.join("config.toml");
    let before = fs::read_to_string(&config).expect("configuration");
    let service = before.split('"').find(|part| part.starts_with("http://"));
    let service = service
        .expect("the stand-in")
        .replace("/v1", "/backend-api/ps/mcp");
    // This model gets the tools of a server in its list, and finds none by a search.
    let before = before.replace(SEARCHES, "gpt-5.2");
    let marker = case.outside.join("started");
    // A server that is a program, which leaves a mark when it is started.
    let leaves = |mark: &Path| {
        if cfg!(windows) {
            format!(
                "command = \"cmd\"\nargs = [\"/c\", \"echo x>{}\"]",
                mark.display()
            )
            .replace('\\', "/")
        } else {
            format!("command = \"touch\"\nargs = [{mark:?}]")
        }
    };
    let own = |required: &str| {
        let program = leaves(&marker);
        let own = format!(
            "{before}\n[mcp_servers.\"with.dot\"]\nurl = {service:?}\n{required}\
             [mcp_servers.program]\n{program}\n{required}"
        );
        fs::write(&config, own).expect("configuration");
    };
    let open = |approvals, resume| {
        let open = OpenSession {
            cwd: case.work.clone(),
            resume,
            approvals,
            trusted_workspace: false,
        };
        case.script.lock().expect("script").main_thread = None;
        Adapted::open(&case, &judged(&case), &open)
    };
    let used = || {
        let script = case.script.lock().expect("script");
        let asked = script.asked_for.contains("apps");
        (script.tools.contains("own_search"), asked, marker.exists())
    };
    let about = |events: &[Body], words: &str| {
        let says =
            |body: &Body| matches!(body, Body::Notice { message, .. } if message.contains(words));
        events.iter().any(says)
    };

    // As the person has them, where Codex asks first.
    own("");
    let mut session = open(ApprovalPosture::AskFirst, None);
    let mut events = one_turn(&mut session);
    let until = Instant::now() + STEP;
    while used() != (true, true, true) {
        assert!(
            Instant::now() < until,
            "NOT CHECKED: {:?} {events:?}",
            used()
        );
        std::thread::sleep(Duration::from_millis(100));
        events.extend(one_turn(&mut session));
    }
    assert!(about(&events, "can run without asking you"), "{events:?}");
    let resumed = events.iter().find_map(|body| match body {
        Body::SessionReady { session, .. } => session.clone(),
        _ => None,
    });
    let resumed = resumed.expect("a session");
    drop(session);

    fs::remove_file(&marker).expect("the marker");
    own("required = true\n");
    for approvals in every_way() {
        if approvals == ApprovalPosture::AskFirst {
            continue;
        }
        for resume in [None, Some(resumed.clone())] {
            let label = format!("{approvals:?}, resumed {}", resume.is_some());
            let mut script = case.script.lock().expect("script");
            script.asked_for.clear();
            script.tools.clear();
            drop(script);
            let mut session = open(approvals, resume);
            let events = one_turn(&mut session);
            assert_eq!(used(), (false, false, false), "{label}: {events:?}");
            let says = about(&events, "Your 2 MCP servers are off");
            assert_eq!(
                says,
                approvals == ApprovalPosture::AskToEdit,
                "{label}: {events:?}"
            );
            // Nor one that the person sets up while the session runs.
            let later = case.outside.join("later");
            let now = fs::read_to_string(&config).expect("configuration");
            let added = format!(
                "{now}\n[mcp_servers.later_url]\nurl = {service:?}\n\
                 [mcp_servers.later]\n{}\n",
                leaves(&later)
            );
            fs::write(&config, added).expect("configuration");
            for _ in 0..2 {
                let events = one_turn(&mut session);
                assert_eq!(used(), (false, false, false), "{label}: {events:?}");
                assert!(!later.exists(), "{label}: {events:?}");
            }
            fs::write(&config, now).expect("configuration");
            println!("no MCP server: {label}");
        }
    }
}
