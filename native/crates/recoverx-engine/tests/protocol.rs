use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::Value;

#[test]
fn ndjson_stdio_protocol_round_trip() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recoverx-engine"))
        .arg("serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn engine");

    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, "{{\"id\":\"info-1\",\"method\":\"engine.info\",\"params\":{{}}}}").unwrap();
        writeln!(stdin, "{{\"id\":\"list-1\",\"method\":\"devices.list\",\"params\":{{}}}}").unwrap();
        writeln!(stdin, "{{\"id\":\"bad-1\",\"method\":\"nope\",\"params\":{{}}}}").unwrap();
        writeln!(stdin, "not-json").unwrap();
        stdin.flush().unwrap();
    }

    let stdout = child.stdout.take().expect("stdout");
    let mut lines = BufReader::new(stdout).lines();
    let first: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    let second: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    let third: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    let fourth: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();

    assert_eq!(first["id"], "info-1");
    assert_eq!(first["result"]["name"], "RecoverX Native Engine");
    assert_eq!(first["result"]["capabilities"]["deviceDiscovery"], true);

    assert_eq!(second["id"], "list-1");
    assert!(second["result"]["devices"].is_array());

    assert_eq!(third["id"], "bad-1");
    assert_eq!(third["error"]["code"], "METHOD_NOT_FOUND");

    assert_eq!(fourth["id"], "");
    assert_eq!(fourth["error"]["code"], "INVALID_JSON");

    drop(child.stdin.take());
    let status = child.wait().expect("engine exits cleanly on EOF");
    assert!(status.success());
}
