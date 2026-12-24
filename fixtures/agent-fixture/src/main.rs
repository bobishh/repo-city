mod acp;
mod codex;

use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, Write},
    path::Path,
};

type Requests = io::Lines<io::StdinLock<'static>>;

fn main() {
    let mut args = env::args();
    let executable = args.next().unwrap();
    let name = Path::new(&executable)
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap();
    let mut requests = io::stdin().lock().lines();
    match name {
        "agy" | "grok" | "muse" => acp::cli(name, args.collect(), &mut requests),
        "acp-model-config" => acp::models(true, &mut requests),
        "acp-model-legacy" => acp::models(false, &mut requests),
        "acp-effort" => acp::effort(&mut requests),
        "codex" | "explicit-codex" => codex::launcher(name, args.collect(), &mut requests),
        _ => match args.next().as_deref() {
            Some("configured-architect") => acp::architect(args.collect(), &mut requests),
            Some("codex-writer") => {
                let phase = args.next().unwrap();
                codex::writer(&phase, &mut requests);
            }
            Some("codex-models") => codex::models(&mut requests),
            Some("codex-stop") => codex::stop(&mut requests),
            mode => panic!("Unknown agent fixture mode: {mode:?}"),
        },
    }
}

fn requests(input: &mut Requests) -> impl Iterator<Item = Value> + '_ {
    input.map(|line| serde_json::from_str(&line.unwrap()).unwrap())
}

fn read(input: &mut Requests) -> Value {
    requests(input).next().expect("Expected another request")
}

fn emit(frame: Value) {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &frame).unwrap();
    out.write_all(b"\n").unwrap();
    out.flush().unwrap();
}

fn reply(request: &Value, result: Value) {
    emit(json!({"id": request["id"], "result": result}));
}

fn reject(request: &Value, message: &str) {
    emit(json!({"id": request["id"], "error": {"message": message}}));
}
