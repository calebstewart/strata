//! The daemon over a real socket, with a stand-in for AeroSpace.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};
use strata_base::test_support::write_executable;

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Client(BufReader<UnixStream>);

impl Client {
    fn send(&mut self, method: &str, params: Value) {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        writeln!(self.0.get_mut(), "{line}").unwrap();
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        self.send(method, params);
        let mut reply = self.read();
        match reply.get("error") {
            Some(error) => Err(error.clone()),
            None => Ok(reply["result"].take()),
        }
    }
}

/// One monitor, whose workspace is kept in a file.
const AEROSPACE: &str = r#"#!/bin/sh
at="$(dirname "$0")/shown"
case $1 in
list-monitors) echo '[{"monitor-id":1,"monitor-name":"A"}]';;
list-workspaces) printf '[{"workspace":"%s","monitor-id":1,"workspace-is-visible":true,"workspace-is-focused":true}]' "$(cat "$at")";;
list-windows) echo '[]';;
workspace|summon-workspace) printf %s "$2" > "$at";;
esac
"#;

fn start(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_strata-core-macos"));
    command
        .env("STRATA_SOCKET", dir.join("core.sock"))
        .env("HOME", dir)
        .arg("--config")
        .arg(dir.join("config.json"));
    command
}

fn connect(dir: &Path) -> Client {
    for _ in 0..500 {
        if let Ok(stream) = UnixStream::connect(dir.join("core.sock")) {
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            return Client(BufReader::new(stream));
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("the daemon did not start");
}

fn project<'a>(projects: &'a Value, name: &str) -> &'a Value {
    projects
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == name)
        .unwrap()
}

#[test]
fn projects_over_the_socket_and_across_a_restart() {
    // Not the default temporary directory: its path is too long for a socket
    // on some machines.
    let dir = tempfile::Builder::new()
        .prefix("strata")
        .tempdir_in("/tmp")
        .unwrap();
    let dir = dir.path();
    std::fs::write(dir.join("shown"), "1").unwrap();
    write_executable(&dir.join("aerospace"), AEROSPACE);
    std::fs::write(
        dir.join("config.json"),
        json!({
            "aerospace": dir.join("aerospace"),
            "terminal": ["true"],
            "database": dir.join("core.sqlite"),
        })
        .to_string(),
    )
    .unwrap();
    let repo = dir.join("demo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();

    let daemon = Daemon(start(dir).spawn().unwrap());
    let mut client = connect(dir);
    let mode = std::fs::metadata(dir.join("core.sock"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    let mut watcher = connect(dir);
    watcher
        .call("state.subscribe", json!({"parts": ["projects"]}))
        .unwrap();

    let opened = client.call("project.open", json!({"path": repo})).unwrap();
    assert_eq!(opened["project"]["active"], true);
    assert_eq!(opened["launched"], 1);

    // The watcher hears of it without asking.
    while !watcher.read().to_string().contains("\"demo\"") {}

    for (method, params) in [
        ("project.open", json!({"project": "nope"})),
        ("project.open", json!({"projet": "demo"})),
        ("project.open", json!({"path": "relative"})),
        ("no.such", json!({})),
    ] {
        assert!(client.call(method, params).is_err(), "{method}");
    }
    // An error leaves the connection usable. No params at all is fine too,
    // as the command sends.
    client.call("project.list", Value::Null).unwrap();
    client.call("wm.changed", Value::Null).unwrap();

    assert_eq!(client.call("agent.list", json!({})).unwrap(), json!([]));
    let spawn = json!({"cwd": repo, "prompt": "hello"});
    let refused = client.call("agent.spawn", spawn).unwrap_err();
    assert!(refused.to_string().contains("strata-sidecar"), "{refused}");

    // A timer that rang stays until it is answered.
    let mut ringing = connect(dir);
    ringing
        .call("state.subscribe", json!({"parts": ["ringing"]}))
        .unwrap();
    client
        .call("timer.start", json!({"seconds": 1, "label": "tea"}))
        .unwrap();
    let rang = ringing.read()["params"]["value"][0].take();
    assert_eq!(rang["summary"], "tea");
    let answer = json!({"id": rang["id"], "snooze": true});
    client.call("timer.answer", answer.clone()).unwrap();
    assert!(client.call("timer.answer", answer).is_err());
    assert_eq!(ringing.read()["params"]["value"], json!([]));
    let state = client.call("state.get", json!({"parts": ["timers"]}));
    assert_eq!(state.unwrap()["state"]["timers"][0]["snoozed"], true);

    // The real thing, which only a Mac has, and not in every sandbox.
    match client.call("awake.set", json!({"on": true, "minutes": 1})) {
        Ok(awake) => assert_eq!(awake["inhibiting"], true, "{awake}"),
        Err(e) => assert!(e.to_string().contains("refused to stay awake"), "{e}"),
    }
    client.call("awake.set", json!({"on": false})).unwrap();
    assert_eq!(client.call("awake.get", Value::Null).unwrap()["on"], false);

    let second = start(dir).output().unwrap();
    assert!(!second.status.success());
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(stderr.contains("another strata-core"), "{stderr}");

    drop(daemon);
    let _daemon = Daemon(start(dir).spawn().unwrap());
    // The old socket file is still there until the new daemon replaces it.
    let projects = connect(dir).call("project.list", Value::Null).unwrap();
    assert_eq!(project(&projects, "demo")["open"], true);
}
