"""ACP fixture for a configured executable with a literal argument."""

import json
import os
from pathlib import Path
import sys
import time


assert sys.argv[1:] == ["fixture argument; literal"]
session = f"fixture-{os.getpid()}"
pending = None


def emit(**frame):
    print(json.dumps({"jsonrpc": "2.0", **frame}), flush=True)


def update(update, session_id=session):
    emit(method="session/update", params={"sessionId": session_id, "update": update})


def message(text, session_id=session):
    update({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": text},
    }, session_id)


for line in sys.stdin:
    request = json.loads(line)
    method = request["method"]
    params = request["params"]
    if method == "initialize":
        emit(id=request["id"], result={"protocolVersion": 1})
    elif method == "session/new":
        root = Path(params["cwd"])
        assert root.resolve() == Path.cwd().resolve()
        if params["mcpServers"]:
            assert params["mcpServers"][0]["args"] == ["--notes-mcp", "--repo", str(root)]
        else:
            assert not root.joinpath(".git").exists()
            assert root.joinpath("README.md").is_file()
        emit(id=request["id"], result={"sessionId": session})
    elif method == "session/prompt":
        assert params["sessionId"] == session
        prompt = params["prompt"][0]["text"]
        if "Fixture cancellation" in prompt:
            pending = request["id"]
            message("Pending cancellation")
            continue
        if "Fixture wrong session" in prompt:
            message("Unrelated response", session + "-other")
            emit(id=request["id"], result={"stopReason": "end_turn", "sessionId": session + "-other"})
            continue
        if "Fixture failure" in prompt:
            message("malformed fixture output")
        else:
            update({
                "sessionUpdate": "tool_call",
                "toolCallId": "readme",
                "title": "Read README",
                "kind": "read",
                "status": "completed",
                "locations": [{"path": "README.md", "line": 1}],
            })
            message("Unrelated response", session + "-other")
            time.sleep(0.35)
            message(json.dumps({
                "constraints": [],
                "tasks": [{
                    "title": "Index new source files",
                    "scope": "src/index.rs",
                    "acceptance": "New files appear in the index",
                    "prerequisites": [],
                }],
            }))
        emit(id=request["id"], result={"stopReason": "end_turn"})
    elif method == "session/cancel":
        assert params["sessionId"] == session and pending is not None
        emit(id=pending, result={"stopReason": "end_turn"})
        pending = None
    else:
        raise AssertionError(method)
