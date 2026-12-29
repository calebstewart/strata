//! `strata agent hook`: the command an agent CLI's hooks run.
//!
//! Claude Code runs it for each hook event with the event's JSON on stdin,
//! and reads its exit code and stdout: exit 2 blocks the action on several
//! events, other non-zero codes show a "hook failed" notice, and stdout is
//! parsed for decisions (or, on `SessionStart` and `UserPromptSubmit`,
//! added to Claude's context). So whatever happens here, the hook exits 0
//! and prints nothing; it is read-only and never returns a decision. If
//! strata-core is down or slow the event is dropped: the daemon's state is
//! level-triggered and catches up with the next one.
//!
//! Set `STRATA_HOOK_DEBUG=1` to see why an event was dropped (on stderr,
//! which Claude Code only shows in its debug output for a hook that exits
//! 0).

use std::io::Read;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::Client;

/// The socket read/write timeout for the one call.
const CALL_TIMEOUT: Duration = Duration::from_millis(500);
/// Total time the hook may take after reading stdin, whatever blocks
/// (connecting to a daemon whose accept queue is full blocks without
/// timeout).
const DEADLINE: Duration = Duration::from_millis(1000);
/// Strings longer than this are cut: nothing strata reads needs more, and
/// the socket refuses lines over 1 MiB (a `PostToolUse` carries the whole
/// output of the tool).
const MAX_STRING: usize = 2048;
/// If the event is still larger than this, nested values are dropped.
const MAX_EVENT: usize = 256 * 1024;

pub fn run(adapter: &str) {
    let debug = std::env::var_os("STRATA_HOOK_DEBUG").is_some_and(|v| !v.is_empty() && v != "0");
    if let Err(err) = forward(adapter) {
        if debug {
            eprintln!("strata agent hook: {err}");
        }
    }
}

fn forward(adapter: &str) -> Result<(), String> {
    // Read all of stdin even if it is huge, so the agent never sees a
    // broken pipe.
    let mut input = Vec::new();
    std::io::stdin()
        .read_to_end(&mut input)
        .map_err(|e| format!("cannot read stdin: {e}"))?;
    let mut payload: Value =
        serde_json::from_slice(&input).map_err(|e| format!("stdin is not JSON: {e}"))?;
    shrink(&mut payload);
    let params = json!({
        "adapter": adapter,
        "payload": payload,
        "pid": agent_pid(),
    });

    let (tx, rx) = mpsc::channel();
    // A thread, so the deadline holds even where the socket has no timeout
    // (connect). It is abandoned, not joined, when the deadline passes.
    std::thread::spawn(move || {
        let result = (|| {
            let mut client = Client::connect_default().map_err(|e| e.to_string())?;
            client
                .set_timeout(Some(CALL_TIMEOUT))
                .map_err(|e| e.to_string())?;
            client
                .call("agent.event", params)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })();
        let _ = tx.send(result);
    });
    match rx.recv_timeout(DEADLINE) {
        Ok(result) => result,
        Err(_) => Err("strata-core did not answer in time".into()),
    }
}

/// Cuts long strings, and if that is not enough, drops nested values.
fn shrink(payload: &mut Value) {
    truncate_strings(payload);
    if payload.to_string().len() <= MAX_EVENT {
        return;
    }
    if let Some(object) = payload.as_object_mut() {
        object.retain(|_, v| !(v.is_object() || v.is_array()));
    }
}

fn truncate_strings(value: &mut Value) {
    match value {
        Value::String(s) if s.len() > MAX_STRING => {
            let mut end = MAX_STRING;
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            s.truncate(end);
        }
        Value::Array(items) => items.iter_mut().for_each(truncate_strings),
        Value::Object(map) => map.values_mut().for_each(truncate_strings),
        _ => {}
    }
}

/// The agent's process: the hook's parent, skipping the shell the agent
/// may run hooks through. The daemon watches it to notice an agent that
/// dies without ending its session.
fn agent_pid() -> Option<i64> {
    let mut pid = i64::from(std::os::unix::process::parent_id());
    for _ in 0..4 {
        let (comm, ppid) = stat(pid)?;
        if !matches!(
            comm.as_str(),
            "sh" | "bash" | "dash" | "zsh" | "fish" | "env" | "timeout"
        ) {
            return (pid > 1).then_some(pid);
        }
        pid = ppid;
    }
    None
}

/// `comm` and parent pid, from the kernel: macOS has no `/proc`.
#[cfg(target_os = "macos")]
fn stat(pid: i64) -> Option<(String, i64)> {
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: all zeroes is a valid `proc_bsdinfo` (integers only), and
    // `proc_pidinfo` writes at most `size` bytes to it.
    let (info, read) = unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let read = libc::proc_pidinfo(
            pid.try_into().ok()?,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        );
        (info, read)
    };
    if read != size {
        return None;
    }
    let comm: Vec<u8> = info
        .pbi_comm
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    let comm = String::from_utf8_lossy(&comm).into_owned();
    Some((comm, info.pbi_ppid.into()))
}

/// `comm` and parent pid from `/proc/<pid>/stat`.
#[cfg(not(target_os = "macos"))]
fn stat(pid: i64) -> Option<(String, i64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_owned();
    let ppid = text[close + 1..].split_whitespace().nth(1)?.parse().ok()?;
    Some((comm, ppid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_events_are_cut_down() {
        let mut v = json!({
            "hook_event_name": "PostToolUse",
            "tool_input": {"command": "é".repeat(3000)},
            "tool_response": {"stdout": "x".repeat(10)},
        });
        shrink(&mut v);
        let command = v["tool_input"]["command"].as_str().unwrap();
        assert!(command.len() <= MAX_STRING && command.len() >= MAX_STRING - 1);
        assert_eq!(v["tool_response"]["stdout"], "xxxxxxxxxx");

        let mut v = json!({
            "hook_event_name": "PostToolUse",
            "session_id": "s",
            "tool_response": {"lines": vec!["x".repeat(MAX_STRING); 200]},
        });
        shrink(&mut v);
        assert_eq!(
            v,
            json!({"hook_event_name": "PostToolUse", "session_id": "s"})
        );
    }

    #[test]
    fn our_own_parent_is_found() {
        // The test runner is not a shell, so it is the "agent".
        assert_eq!(
            agent_pid(),
            Some(i64::from(std::os::unix::process::parent_id()))
        );
        let (comm, _) = stat(i64::from(std::process::id())).unwrap();
        assert!(!comm.is_empty());
    }
}
