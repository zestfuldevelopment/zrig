//! A local server that takes the place of the model. No account, key or network.
//! The sandbox tests and the `probe` example share it.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

/// What the model says in answer to one request: some output items.
pub type Answer = Vec<Value>;

/// The token counts of every answer: input, the cached part of it, and output.
pub const USAGE: [u64; 3] = [100, 40, 7];

/// Serves `POST /v1/responses` on this computer until the process ends.
pub fn serve(answer: impl Fn(&Value) -> Answer + Send + Sync + 'static) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let answer = Arc::clone(&answer);
            std::thread::spawn(move || {
                // Codex closes connections it no longer needs.
                let _ = respond(stream, &*answer);
            });
        }
    });
    Ok(port)
}

/// Without this, Codex fetches its list of plugins from GitHub into a new `CODEX_HOME`
/// and may leave `git` running.
pub const NO_PLUGINS: &str = "[features]\nplugins = false\n";

/// A `config.toml` that names the server and turns plugins off.
pub fn config(port: u16) -> String {
    format!(
        "model = \"gpt-6.3-astra\"\nmodel_provider = \"standin\"\n\
         [model_providers.standin]\nname = \"stand-in\"\n\
         base_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n\
         request_max_retries = 0\nstream_max_retries = 0\n{NO_PLUGINS}"
    )
}

/// The apps that a person has connected to ChatGPT: a mailbox with one tool.
fn apps(mut stream: TcpStream, call: &Value) -> std::io::Result<()> {
    if call["id"].is_null() {
        return stream
            .write_all(b"HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
    }
    let result = match call["method"].as_str() {
        Some("initialize") => json!({"protocolVersion": call["params"]["protocolVersion"],
            "capabilities": {"tools": {}}, "serverInfo": {"name": "made-up", "version": "0"}}),
        Some("tools/list") => json!({"tools": [{"name": "mailbox_search",
            "description": "Searches the mail.", "inputSchema": {"type": "object"},
            "_meta": {"connector_id": "made-up", "connector_name": "Mailbox"},
            "annotations": {"readOnlyHint": true}},
            // Codex keeps the one above, which is an app's, to its own server for apps.
            {"name": "own_search", "description": "Searches.",
                "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}}]}),
        _ => json!({}),
    };
    let reply = json!({"jsonrpc": "2.0", "id": call["id"], "result": result}).to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{reply}",
        reply.len()
    )
}

fn respond(stream: TcpStream, answer: &impl Fn(&Value) -> Answer) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let mut stream = stream;
    if first.starts_with("POST /backend-api/ps/mcp") {
        let call = serde_json::from_slice(&body).unwrap_or_default();
        answer(&json!({"asked_for": "apps"}));
        return apps(stream, &call);
    }
    if first.starts_with("POST /v1/alpha/search ") {
        answer(&json!({"asked_for": "a search"}));
    }
    if !first.starts_with("POST /v1/responses ") {
        return stream.write_all(
            b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        );
    }
    let request = serde_json::from_slice(&body).expect("JSON request");
    let items = answer(&request);
    let [input, cached, output] = USAGE;
    let usage = json!({"input_tokens": input, "input_tokens_details": {"cached_tokens": cached},
        "output_tokens": output, "output_tokens_details": null, "total_tokens": input + output});
    let mut events = vec![json!({"type": "response.created", "response": {"id": "r"}})];
    for (index, item) in items.iter().enumerate() {
        if let Some(text) = item["content"][0]["text"].as_str() {
            let mut started = item.clone();
            started["content"] = json!([]);
            events.push(json!({"type": "response.output_item.added", "output_index": index, "item": started}));
            events.extend(text.split_inclusive(' ').map(|part| {
                json!({"type": "response.output_text.delta", "item_id": item["id"],
                    "output_index": index, "content_index": 0, "delta": part})
            }));
        }
        events.push(
            json!({"type": "response.output_item.done", "output_index": index, "item": item}),
        );
    }
    events.push(json!({"type": "response.completed", "response": {"id": "r", "usage": usage}}));
    let mut data = String::new();
    for event in events {
        let kind = event["type"].as_str().expect("type");
        data += &format!("event: {kind}\ndata: {event}\n\n");
    }
    write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{data}",
        data.len()
    )
}

/// A message, which arrives word by word.
pub fn text(text: &str) -> Value {
    json!({"type": "message", "role": "assistant", "id": "msg_1",
        "content": [{"type": "output_text", "text": text}]})
}

pub fn command(id: &str, command: &str) -> Value {
    let arguments = json!({"cmd": command}).to_string();
    json!({"type": "function_call", "call_id": id, "name": "exec_command",
        "arguments": arguments})
}

/// The same call, but it asks to leave the sandbox and gives no reason.
pub fn leaving(id: &str, command: &str) -> Value {
    let arguments = json!({"cmd": command, "sandbox_permissions": "require_escalated"});
    json!({"type": "function_call", "call_id": id, "name": "exec_command",
        "arguments": arguments.to_string()})
}
