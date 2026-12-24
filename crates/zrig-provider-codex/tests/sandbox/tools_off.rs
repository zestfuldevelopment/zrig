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

/// A model that calls its tools from JavaScript. The other calls them one by one.
const SEARCHES: &str = "gpt-6.3-astra";

/// Asks for everything that zrig switches off, also by the older names. For apps Codex
/// takes that over the newer one.
const OWN: [&str; 2] = [
    "web_search = \"live\"\n",
    "apps = true\nplugins = true\nimage_generation = true\nconnectors = true\nimagegenext = true\nstandalone_web_search = true\n\
     enable_request_compression = false\n\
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
        ("plugins = false\n".into(), OWN[1].into()),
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
fn offered(case: &Case) -> [bool; 3] {
    let script = case.script.lock().expect("script");
    let tools = &script.tools;
    assert!(tools.contains("exec"), "NOT CHECKED: {tools}");
    [
        SEARCH.iter().any(|name| tools.contains(name)),
        tools.contains(APPS),
        tools.contains(PICTURES),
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
    assert_eq!(offered(case), [true, listed, true], "NOT CHECKED");
    let mut script = case.script.lock().expect("script");
    let asked = std::mem::take(&mut script.asked_for);
    assert!(asked.contains("apps"), "NOT CHECKED: {asked:?}");
    let searched = asked.contains("a search");
    assert_eq!(searched, model == SEARCHES, "NOT CHECKED: {asked:?}");
    script.tools.clear();
    thread
}

fn offers_none(model: &str, approvals: ApprovalPosture) {
    let case = signed_in(model);
    let thread = offers_all(&case, model);
    for resume in [None, Some(ProviderSessionId(thread))] {
        let label = format!("{model}, {approvals:?}, resumed {}", resume.is_some());
        let open = OpenSession {
            cwd: case.work.clone(),
            resume,
            approvals,
            trusted_workspace: false,
        };
        let codex = zrig_provider_codex::Codex::default();
        let mut session = Adapted::open(&case, &codex, &open);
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
        assert_eq!(offered(&case), [false; 3], "{label}");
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
            for approvals in [ApprovalPosture::AskFirst, ApprovalPosture::ProviderDefault] {
                scope.spawn(move || offers_none(model, approvals));
            }
        }
    });
}
