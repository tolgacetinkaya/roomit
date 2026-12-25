//! One local client per stdio process. Only the desktop app can change grants.
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

const MAX_LINE: u64 = 1024 * 1024;
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
pub(super) const RESOURCES: &str = "roomit_resources";
pub(super) const MODELS: &str = "roomit_models";
pub(super) const UNUSED: &str = "roomit_unused_dependencies";
pub(super) const BUDGETS: &str = "roomit_resource_budgets";
const TOOLS: [(&str, &str); 4] = [
    (BUDGETS, "Check soft CPU, RAM and GPU budgets and current usage for configured AI tools before starting parallel tasks. Respect recommendations. No limits are enforced."),
    (RESOURCES, "Sample local CPU, RAM, AI process GPU and disk capacities. Missing readings are unknown."),
    (MODELS, "Summarize model files by format in the last saved scan. Logical sizes, no paths."),
    (UNUSED, "Check the project selected in Roomit for potentially unused dependencies. Review candidates manually before making changes."),
];

fn tools() -> Value {
    let entries: Vec<_> = TOOLS.iter().map(|(name, description)| json!({
        "name": name, "description": description,
        "inputSchema": {"type":"object", "properties":{}, "additionalProperties":false},
        "annotations": {"readOnlyHint":true, "openWorldHint":false}
    })).collect();
    json!({"tools":entries})
}

#[derive(PartialEq)]
enum State { New, Negotiated, Ready }

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code, "message":message}})
}

fn respond(
    state: &mut State, line: &[u8], call: &mut impl FnMut(&str) -> Result<Value, &'static str>
) -> Option<Value> {
    let Ok(msg) = serde_json::from_slice::<Value>(line) else {
        return Some(error(&Value::Null, -32700, "Parse error"));
    };
    let method = msg["method"].as_str().unwrap_or_default();
    if msg["jsonrpc"] != "2.0" || method.is_empty() {
        return Some(error(&Value::Null, -32600, "Invalid request"));
    }
    let Some(id) = msg.get("id") else {
        if method == "notifications/initialized" && *state == State::Negotiated {
            *state = State::Ready;
        }
        return None;
    };
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return Some(error(&Value::Null, -32600, "Invalid request ID"));
    }
    let params = &msg["params"];
    let result = match method {
        "ping" => json!({}),
        "initialize" if *state == State::New => {
            let Some(requested) = params["protocolVersion"].as_str() else {
                return Some(error(id, -32602, "Missing protocolVersion"));
            };
            let version = if VERSIONS.contains(&requested) { requested } else { VERSIONS[0] };
            *state = State::Negotiated;
            json!({"protocolVersion":version, "capabilities":{"tools":{}},
                "serverInfo":{"name":"roomit", "version":env!("CARGO_PKG_VERSION")}})
        }
        _ if *state != State::Ready => return Some(error(id, -32002, "Initialize first")),
        "tools/list" => tools(),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            if !TOOLS.iter().any(|(tool, _)| *tool == name)
                || params.get("arguments").is_some_and(|a| !a.as_object().is_some_and(|obj| obj.is_empty()))
            {
                return Some(error(id, -32602, "Unknown tool or unexpected arguments"));
            }
            let (text, failed) = match call(name) {
                Ok(data) => (data.to_string(), false),
                Err(reason) => (reason.to_owned(), true),
            };
            json!({"content":[{"type":"text", "text":text}], "isError":failed})
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0", "id":id, "result":result}))
}

pub(super) fn serve(
    mut input: impl BufRead, mut output: impl Write,
    mut call: impl FnMut(&str) -> Result<Value, &'static str>
) -> io::Result<()> {
    let mut state = State::New;
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = input.by_ref().take(MAX_LINE + 1).read_until(b'\n', &mut line)?;
        if n == 0 { return Ok(()); }
        if n as u64 > MAX_LINE { return Err(io::ErrorKind::InvalidData.into()); }
        if let Some(reply) = respond(&mut state, &line, &mut call) {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_and_only_argument_free_tools() {
        let input = br#"{"jsonrpc":"2.0","id":0,"method":"tools/list"}
{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2025-03-26"}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"roomit_unused_dependencies","arguments":{"path":"elsewhere"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"roomit_resources"}}
{"jsonrpc":"2.0","method":"tools/call","params":{"name":"roomit_models"}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"roomit_models","arguments":{}}}
"#;
        let mut output = vec![];
        let mut calls = vec![];
        serve(&input[..], &mut output, |name| {
            calls.push(name.to_owned());
            if name == MODELS { Err("disabled") } else { Ok(json!({"cpu":7})) }
        }).unwrap();
        assert_eq!(calls, [RESOURCES, MODELS]);
        let replies: Vec<Value> = output.lines().map(|s| serde_json::from_str(&s.unwrap()).unwrap()).collect();
        assert_eq!(replies.len(), 6);
        assert_eq!(replies[0]["error"]["code"], -32002);
        assert_eq!(replies[1]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(replies[2]["result"]["tools"].as_array().unwrap().len(), 4);
        assert_eq!(replies[3]["error"]["code"], -32602);
        assert_eq!(replies[4]["result"]["content"][0]["text"], r#"{"cpu":7}"#);
        assert_eq!(replies[5]["result"]["isError"], true);
    }
}
