//! Runs the core without a window, for tests: commands come in on stdin and messages go out on stdout, a line each.
//! `offer` hands over a job as the browser does, and the answer appears as a message of its own.

use ingun_core::{Config, Core};
use serde_json::{Value, json};
use std::{io::BufRead, path::PathBuf};

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let config = Config { data: dir.join("data"), downloads: dir.join("files"), apps: None, kind: "test".into() };
    let core = Core::start(config, Box::new(|m| println!("{m}")));
    println!("{}", json!({"type": "up"}));
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let command: Value = serde_json::from_str(&line).expect("JSON");
        match command["c"].as_str() {
            Some("offer") => {
                let question = core.offer(&command["job"], command["known"] == json!(true), Box::new(|how, token| println!("{}", json!({"type": "answer", "state": how, "token": token}))));
                println!("{}", json!({"type": "offered", "id": question}));
            }
            Some("withdraw") => core.withdraw(command["id"].as_u64().unwrap()),
            _ => drop(core.command(&command)),
        }
    }
    core.stop();
}
