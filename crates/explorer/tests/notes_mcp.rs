#![cfg(not(target_arch = "wasm32"))]

use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

#[test]
fn list_notes_continues_in_original_order_after_checkout_notes_change() {
    let config = tempfile::tempdir().unwrap();
    let root = config.path().canonicalize().unwrap();
    let scope = root.to_str().unwrap();
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_vibe-city"))
        .args(["--notes-mcp", "--repo", scope])
        .env("VIBE_CITY_CONFIG_DIR", &root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = mcp.stdin.take().unwrap();
    let mut output = BufReader::new(mcp.stdout.take().unwrap());
    let mut list = |offset: usize| {
        let request = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "list_notes", "arguments": {"offset": offset, "state": "unread"}}
        });
        writeln!(input, "{request}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        let page = &reply["result"]["structuredContent"];
        let ids = page["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|note| note["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        (
            ids,
            page["next_offset"].as_u64().map(|value| value as usize),
        )
    };

    // Given a listing with 53 notes, read the first page.
    assert_eq!(list(0), (vec![], None));
    let db = Connection::open(root.join("review-notes.sqlite3")).unwrap();
    db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    let insert = |id: &str, text: &str| {
        let payload = json!({
            "id": id, "revision": "fixture",
            "anchor": {"path": "src/lib.rs", "before": false, "start": 1, "end": 1},
            "preset": {"id": "note", "label": "Note", "spray": "", "prompt": "", "color": [0, 0, 0]},
            "text": text
        });
        db.execute(
            "INSERT INTO review VALUES (?1, ?2, ?3)",
            params![scope, id, payload.to_string()],
        )
        .unwrap();
    };
    for index in 0..53 {
        let id = format!("note-{index}");
        insert(&id, &id);
    }
    let (first, next) = list(0);
    assert_eq!(first.len(), 50);
    assert_eq!(first[49], "note-3");

    // When another connection adds notes and changes the visibility of two unread notes.
    insert("copy", "note-2");
    insert("new-note", "new-note");
    db.execute(
        "DELETE FROM review WHERE scope = ?1 AND id = 'note-1'",
        [scope],
    )
    .unwrap();
    db.execute(
        "INSERT INTO note_states VALUES (?1, 'note-0', 'addressed')",
        [scope],
    )
    .unwrap();
    let continued = list(next.unwrap());
    let retried = list(next.unwrap());
    let refreshed = list(0);
    drop(input);
    assert!(mcp.wait().unwrap().success());

    // Then only the surviving original note appears on the final page.
    assert_eq!(continued, (vec!["note-2".into()], None));
    assert_eq!(retried, continued);
    assert_eq!(refreshed.0[0], "new-note");
}
