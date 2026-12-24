use super::*;
use std::collections::HashMap;

pub(super) fn launcher(name: &str, args: Vec<String>, input: &mut Requests) {
    assert_eq!(args, ["app-server", "--stdio"]);
    let request = read(input);
    reply(&request, json!({"launcher": name}));
}

pub(super) fn writer(phase: &str, input: &mut Requests) {
    let mut calls = HashMap::new();
    for request in requests(input).filter(|request| request.get("id").is_some()) {
        let method = request["method"].as_str().unwrap();
        let params = &request["params"];
        let thread = params["threadId"].as_str();
        let count = calls
            .entry((method.to_owned(), thread.map(str::to_owned)))
            .or_insert(0);
        *count += 1;
        let result = match method {
            "thread/resume" => {
                assert_eq!(thread, Some("source"));
                assert_eq!(params["excludeTurns"], true);
                if phase == "resume" {
                    reject(&request, "thread source already has an active writer");
                    continue;
                }
                json!({"thread": {"id": "source"}})
            }
            "thread/fork" => {
                assert_eq!(thread, Some("source"));
                assert_eq!(params["excludeTurns"], true);
                assert_eq!(params["deferGoalContinuation"], true);
                assert_eq!(*count, 1);
                json!({"thread": {"id": "independent"}})
            }
            "turn/start" => {
                assert_eq!(params["input"][0]["text"], "camera\n\nExplain the file");
                assert_eq!(*count, 1);
                if thread == Some("source") {
                    assert_ne!(phase, "resume");
                    let message = if phase == "turn" {
                        "thread source already has an active writer"
                    } else {
                        "test rejection"
                    };
                    reject(&request, message);
                    continue;
                }
                assert_eq!(thread, Some("independent"));
                assert_ne!(phase, "reject");
                if phase == "turn" {
                    emit(
                        json!({"method": "item/completed", "params": {"threadId": thread, "turnId": "independent-turn", "item": {
                            "type": "commandExecution", "id": "large-command", "aggregatedOutput": "x".repeat(2 * 1024 * 1024)
                        }}}),
                    );
                }
                json!({"turn": {"id": "independent-turn"}})
            }
            "initialize" | "thread/realtime/stop" | "model/list" => json!({}),
            _ => panic!("Unexpected writer method: {method}"),
        };
        reply(&request, result);
    }
}

pub(super) fn models(input: &mut Requests) {
    for request in requests(input).filter(|request| request.get("id").is_some()) {
        let params = &request["params"];
        let result = match request["method"].as_str().unwrap() {
            "thread/start" => json!({"thread": {"id": "thread"}, "model": "first"}),
            "model/list" => {
                assert_eq!(params["limit"], 100);
                assert_eq!(params["includeHidden"], false);
                match params.get("cursor") {
                    Some(Value::Null) => json!({"data": [
                        {"model": "first", "displayName": "First", "supportedReasoningEfforts": [{"reasoningEffort": "low"}], "defaultReasoningEffort": "low"},
                        {"model": "hidden", "hidden": true}
                    ], "nextCursor": "page-two"}),
                    Some(cursor) if cursor == "page-two" => json!({"data": [
                        {"model": "first"},
                        {"model": "second", "displayName": "Second", "supportedReasoningEfforts": [{"reasoningEffort": "medium"}, {"reasoningEffort": "high"}], "defaultReasoningEffort": "medium"}
                    ], "nextCursor": null}),
                    cursor => panic!("Unexpected model cursor: {cursor:?}"),
                }
            }
            "turn/start" => {
                assert_eq!(params["model"], "second");
                assert_eq!(params["effort"], "high");
                assert!(
                    params["input"][0]["text"]
                        .as_str()
                        .unwrap()
                        .ends_with("Accepted")
                );
                json!({"turn": {"id": "turn"}})
            }
            "initialize" | "thread/realtime/stop" => json!({}),
            method => panic!("Unexpected model method: {method}"),
        };
        reply(&request, result);
    }
}

pub(super) fn stop(input: &mut Requests) {
    for request in requests(input).filter(|request| request.get("id").is_some()) {
        let result = match request["method"].as_str().unwrap() {
            "thread/start" => json!({"thread": {"id": "thread"}}),
            "turn/start" => json!({"turn": {"id": "active"}}),
            "turn/interrupt" => {
                assert_eq!(
                    request["params"],
                    json!({"threadId": "thread", "turnId": "active"})
                );
                reject(&request, "Stop refused by fixture");
                continue;
            }
            _ => json!({}),
        };
        reply(&request, result);
    }
}
