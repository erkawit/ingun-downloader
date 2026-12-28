//! Has IngUn Antivirus look at finished files, if it is installed. It leaves its address in its folder.

use serde_json::Value;
use std::{path::Path, process::{Command, Stdio}};

/// "clean", "suspicious NAME", "threat NAME", "taken NAME" when the file is in quarantine now, or nothing when the app is
/// not there or could not look at it. This takes a moment.
pub fn check(local: Option<&Path>, file: &Path) -> String {
    let find = || {
        let about: Value = serde_json::from_slice(&std::fs::read(local?.join("IngUn Antivirus/app.json")).ok()?).ok()?;
        Some(about["path"].as_str()?.to_owned()).filter(|p| Path::new(p).is_file())
    };
    let Some(program) = find() else { return String::new() };
    let mut command = Command::new(program);
    command.args(["--check", "--take"]).arg(file).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    command.output().map(|done| verdict(&done.stdout)).unwrap_or_default()
}

fn verdict(answer: &[u8]) -> String {
    let line = answer.split(|b| *b == b'\n').next().unwrap_or_default();
    let said: Value = serde_json::from_slice(line).unwrap_or_default();
    let name = said["name"].as_str().unwrap_or_default();
    match said["result"].as_str() {
        Some("clean") => "clean".into(),
        Some("threat") if said["taken"] == Value::Bool(true) => format!("taken {name}"),
        Some(level @ ("threat" | "suspicious")) => format!("{level} {name}"),
        _ => String::new(),
    }
}

#[cfg(test)]
#[test]
fn reads_answers() {
    assert_eq!(verdict(b"{\"result\":\"clean\"}\n"), "clean");
    assert_eq!(verdict(b"{\"result\":\"threat\",\"name\":\"X\",\"taken\":true}\r\n"), "taken X");
    assert_eq!(verdict(b"{\"result\":\"suspicious\",\"name\":\"Y\"}"), "suspicious Y");
    assert_eq!(verdict(b"no"), "");
}
