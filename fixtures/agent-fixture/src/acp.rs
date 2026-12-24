use super::*;
use std::{fs, thread, time::Duration};

fn emit(frame: Value) {
    let mut frame = frame;
    frame["jsonrpc"] = json!("2.0");
    super::emit(frame);
}

fn reply(request: &Value, result: Value) {
    emit(json!({"id": request["id"], "result": result}));
}

fn update(session: &str, update: Value) {
    emit(json!({"method": "session/update", "params": {"sessionId": session, "update": update}}));
}

fn message(session: &str, text: &str) {
    update(
        session,
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
    );
}

pub(super) fn architect(args: Vec<String>, input: &mut Requests) {
    assert_eq!(args, ["fixture argument; literal"]);
    let session = format!("fixture-{}", std::process::id());
    let other = format!("{session}-other");
    let mut pending = None;
    for request in requests(input) {
        let params = &request["params"];
        match request["method"].as_str().unwrap() {
            "initialize" => reply(&request, json!({"protocolVersion": 1})),
            "session/new" => {
                let root = Path::new(params["cwd"].as_str().unwrap());
                assert_eq!(fs::canonicalize(root).unwrap(), cwd());
                if params["mcpServers"].as_array().unwrap().is_empty() {
                    assert!(!root.join(".git").exists());
                    assert!(root.join("README.md").is_file());
                } else {
                    assert_eq!(
                        params["mcpServers"][0]["args"],
                        json!(["--notes-mcp", "--repo", root])
                    );
                }
                reply(&request, json!({"sessionId": session}));
            }
            "session/prompt" => {
                assert_eq!(params["sessionId"], session);
                let prompt = params["prompt"][0]["text"].as_str().unwrap();
                if prompt.contains("Fixture cancellation") {
                    pending = Some(request);
                    message(&session, "Pending cancellation");
                    continue;
                }
                if prompt.contains("Fixture wrong session") {
                    message(&other, "Unrelated response");
                    reply(
                        &request,
                        json!({"stopReason": "end_turn", "sessionId": other}),
                    );
                    continue;
                }
                if prompt.contains("Fixture failure") {
                    message(&session, "malformed fixture output");
                } else {
                    update(
                        &session,
                        json!({"sessionUpdate": "tool_call", "toolCallId": "readme", "title": "Read README", "kind": "read", "status": "completed", "locations": [{"path": "README.md", "line": 1}]}),
                    );
                    message(&other, "Unrelated response");
                    thread::sleep(Duration::from_millis(350));
                    let plan = json!({"constraints": [], "tasks": [{"title": "Index new source files", "scope": "src/index.rs", "acceptance": "New files appear in the index", "prerequisites": []}]});
                    message(&session, &plan.to_string());
                }
                reply(&request, json!({"stopReason": "end_turn"}));
            }
            "session/cancel" => {
                assert_eq!(params["sessionId"], session);
                reply(&pending.take().unwrap(), json!({"stopReason": "end_turn"}));
            }
            method => panic!("Unexpected Architect method: {method}"),
        }
    }
}

pub(super) fn models(config: bool, input: &mut Requests) {
    for request in requests(input) {
        let (method, field) = if config {
            ("session/set_config_option", "value")
        } else {
            ("session/set_model", "modelId")
        };
        assert_eq!(request["method"], method);
        let params = &request["params"];
        assert_eq!(params["sessionId"], "session");
        if config {
            assert_eq!(params["configId"], "model");
        }
        if params[field] == "refused" {
            reject(&request, "Model rejected");
        } else {
            assert_eq!(params[field], "next");
            let result = if config {
                json!({"configOptions": [{"id": "model", "type": "select", "currentValue": "next", "options": [{"value": "next", "name": "Next"}]}]})
            } else {
                json!({})
            };
            super::reply(&request, result);
        }
    }
}

pub(super) fn effort(input: &mut Requests) {
    for request in requests(input) {
        assert_eq!(request["method"], "session/set_config_option");
        let params = &request["params"];
        assert_eq!(params["sessionId"], "session");
        assert_eq!(params["configId"], "reasoning");
        super::reply(
            &request,
            json!({"configOptions": [
                {"id": "model", "category": "model", "type": "select", "currentValue": "default", "options": [{"value": "default", "name": "Default"}]},
                {"id": "reasoning", "category": "thought_level", "type": "select", "currentValue": params["value"], "options": [{"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]}
            ]}),
        );
    }
}

fn cwd() -> std::path::PathBuf {
    fs::canonicalize(env::current_dir().unwrap()).unwrap()
}

fn catalog(provider: &str, current: &str) -> Value {
    let options = [("default", "Default"), ("requested", "Requested")];
    if provider == "grok" {
        let models = options.map(|(value, name)| json!({"modelId": value, "name": name}));
        json!({"models": {"currentModelId": current, "availableModels": models}})
    } else {
        let options = options.map(|(value, name)| json!({"value": value, "name": name}));
        json!({"configOptions": [{"id": "model", "type": "select", "category": "model", "currentValue": current, "options": options}]})
    }
}

pub(super) fn cli(provider: &str, args: Vec<String>, input: &mut Requests) {
    let expected: &[&str] = match provider {
        "agy" => &["acp", "--sandbox"],
        "grok" => &["agent", "stdio"],
        "muse" => &["acp"],
        _ => unreachable!(),
    };
    assert_eq!(args, expected, "{provider}");

    let init = read(input);
    assert_eq!(init["method"], "initialize");
    reply(&init, json!({"protocolVersion": 1, "authMethods": []}));

    let load = read(input);
    let session = match load["method"].as_str().unwrap() {
        "session/load" => {
            assert_eq!(load["params"]["sessionId"], "saved");
            "saved"
        }
        "session/new" => "created",
        method => panic!("Unexpected session method: {method}"),
    };
    let mcp = load["params"]["mcpServers"].as_array().unwrap();
    if provider == "muse" {
        assert_eq!(mcp.len(), 1);
        let server = &mcp[0];
        assert_eq!(server["name"], "repo_city");
        assert!(Path::new(server["command"].as_str().unwrap()).is_absolute());
        let args = server["args"].as_array().unwrap();
        assert_eq!(args[..2], ["--notes-mcp", "--repo"]);
        assert_eq!(fs::canonicalize(args[2].as_str().unwrap()).unwrap(), cwd());
        assert_eq!(server["env"], json!([]));
    } else {
        assert!(mcp.is_empty());
    }
    let mut started = catalog(provider, "default");
    started["sessionId"] = json!(session);
    reply(&load, started);

    let selection = read(input);
    let method = if provider == "grok" {
        "session/set_model"
    } else {
        "session/set_config_option"
    };
    assert_eq!(selection["method"], method);
    assert_eq!(selection["params"]["sessionId"], session);
    let selected = ["modelId", "value"]
        .into_iter()
        .find_map(|field| selection["params"][field].as_str());
    assert_eq!(selected, Some("requested"));
    reply(&selection, catalog(provider, "requested"));

    let prompt = read(input);
    assert_eq!(prompt["method"], "session/prompt");
    assert_eq!(prompt["params"]["sessionId"], session);
    let denied = match prompt["params"]["prompt"][0]["text"].as_str().unwrap() {
        "camera\n\nRead the file" => false,
        "camera\n\nStop after denied tool" => true,
        text => panic!("Unexpected prompt: {text}"),
    };
    emit(
        json!({"method": "session/request_permission", "id": 99, "params": {
            "sessionId": session, "toolCall": {"title": "Read the file"}, "options": [
                {"optionId": "one", "kind": "allow_once"}, {"optionId": "all", "kind": "allow_always"}, {"optionId": "no", "kind": "reject_once"}
            ]
        }}),
    );
    let decision = read(input);
    assert_eq!(decision["id"], 99);
    assert_eq!(
        decision["result"]["outcome"],
        json!({"outcome": "selected", "optionId": if denied { "no" } else { "one" }})
    );
    if provider == "agy" {
        let steer = read(input);
        assert_eq!(steer["method"], "session/prompt");
        assert_eq!(steer["params"]["sessionId"], session);
        assert_eq!(
            steer["params"]["prompt"][0]["text"],
            "camera\n\nOnly report the finding"
        );
        reply(&steer, json!({"stopReason": "end_turn"}));
    }
    if denied {
        message(session, "Permission denied");
        let cancel = read(input);
        assert_eq!(cancel["method"], "session/cancel");
        assert_eq!(cancel["params"]["sessionId"], session);
        reply(&prompt, json!({"stopReason": "cancelled"}));
    } else {
        update(
            session,
            json!({"sessionUpdate": "tool_call", "locations": [{"path": "src/main.rs", "line": 7}]}),
        );
        message(session, "Answer");
        reply(&prompt, json!({"stopReason": "end_turn"}));
    }
    if provider == "agy" && session == "saved" {
        let close = read(input);
        assert_eq!(close["method"], "session/close");
        assert_eq!(close["params"]["sessionId"], session);
        reply(&close, json!({}));
    }
    // Keep the transport open until the host closes stdin.
    for _ in input {}
}
