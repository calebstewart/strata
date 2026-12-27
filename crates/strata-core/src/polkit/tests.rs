use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::helper::{unescape, BoxFuture, Line, Session};
use super::*;

const PASSWORD: &str = "hunter2-correct";
const WRONG: &str = "hunter2-wrong";
const COOKIE: &str = "cookie-1-2-3";

/// What the fake helper does after the cookie.
#[derive(Clone, Copy)]
enum Script {
    /// Asks for a password; `PASSWORD` succeeds, anything else fails.
    Password,
    /// An info line and an error line, then the password prompt.
    Chatty,
}

/// A helper over an in-memory pipe, recording who it was opened for and
/// how many answers it got (never what they were).
struct Fake {
    script: Script,
    opened: Mutex<Vec<String>>,
    cookies_ok: Mutex<bool>,
}

impl Fake {
    fn new(script: Script) -> Arc<Self> {
        Arc::new(Self {
            script,
            opened: Mutex::new(Vec::new()),
            cookies_ok: Mutex::new(true),
        })
    }

    fn opened(&self) -> Vec<String> {
        self.opened.lock().unwrap().clone()
    }
}

impl Helper for Fake {
    fn open<'a>(&'a self, user: &'a str, cookie: &'a str) -> BoxFuture<'a, io::Result<Session>> {
        Box::pin(async move {
            self.opened.lock().unwrap().push(user.to_owned());
            let (agent, helper) = tokio::io::duplex(4096);
            let script = self.script;
            let (hr, mut hw) = tokio::io::split(helper);
            let expected_user = user.to_owned();
            let ok = Arc::new(Mutex::new(true));
            let ok2 = ok.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(hr).lines();
                // As the socket-activated helper: the user, then the cookie.
                let u = lines.next_line().await.ok().flatten().unwrap_or_default();
                let c = lines.next_line().await.ok().flatten().unwrap_or_default();
                if u != expected_user || c != COOKIE {
                    *ok2.lock().unwrap() = false;
                    let _ = hw.write_all(b"FAILURE\n").await;
                    return;
                }
                if matches!(script, Script::Chatty) {
                    let _ = hw
                        .write_all(b"PAM_TEXT_INFO Place your finger\\tnow\n")
                        .await;
                    let _ = hw.write_all(b"PAM_ERROR_MSG Reader \\\"busy\\\"\n").await;
                }
                let _ = hw.write_all(b"PAM_PROMPT_ECHO_OFF Password: \n").await;
                let answer = lines.next_line().await.ok().flatten().unwrap_or_default();
                let reply: &[u8] = if answer == PASSWORD {
                    b"SUCCESS\n"
                } else {
                    b"FAILURE\n"
                };
                let _ = hw.write_all(reply).await;
            });
            let (ar, aw) = tokio::io::split(agent);
            let session = Session::start(ar, aw, None, Some(user), cookie).await?;
            *self.cookies_ok.lock().unwrap() &= *ok.lock().unwrap();
            Ok(session)
        })
    }
}

struct Dir;

impl Directory for Dir {
    fn user(&self, uid: u32) -> Option<(String, String)> {
        match uid {
            0 => Some(("root".into(), "".into())),
            1000 => Some(("caleb".into(), "Caleb Stewart".into())),
            1001 => Some(("alex".into(), "Alex".into())),
            _ => None,
        }
    }

    fn current_uid(&self) -> u32 {
        1000
    }

    fn process_name(&self, pid: u32) -> Option<String> {
        match pid {
            10 => Some("pkexec".into()),
            20 => Some("zsh".into()),
            30 => Some("gnome-disks".into()),
            _ => None,
        }
    }
}

fn agent(helper: Arc<Fake>, max_failures: u32) -> (Arc<StateHub>, Arc<Agent>) {
    let hub = Arc::new(StateHub::new());
    let agent = Agent::new(
        hub.clone(),
        helper,
        Arc::new(Dir),
        max_failures,
        Status::Registered,
    );
    (hub, agent)
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot()
        .parts
        .get(PART)
        .cloned()
        .unwrap_or(Value::Null)
}

fn pkexec_request(uids: Vec<u32>) -> Request {
    Request {
        action_id: "org.freedesktop.policykit.exec".into(),
        message: "Authentication is needed to run `/bin/bash' as the super user".into(),
        icon_name: "".into(),
        details: HashMap::from([
            ("polkit.caller-pid".into(), "10".into()),
            ("polkit.subject-pid".into(), "20".into()),
            ("program".into(), "/bin/bash".into()),
            ("command_line".into(), "/bin/bash -c true".into()),
            ("user".into(), "root".into()),
            ("polkit.message".into(), "x".into()),
        ]),
        cookie: COOKIE.into(),
        uids,
    }
}

/// Waits until `cond` holds for the part's first request, and returns it.
async fn until(hub: &StateHub, cond: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        let r = part(hub)["requests"][0].clone();
        if !r.is_null() && cond(&r) {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("request never matched; part: {}", part(hub));
}

fn prompting(r: &Value) -> bool {
    r["prompt"].is_object() && r["checking"] == false
}

/// Every tracing line of this test binary, from a subscriber installed for
/// the whole process: a thread-local one misses callsites whose interest
/// another test thread cached first, and would leave the log empty (and
/// the checks on it passing). Other tests' lines land here too, which only
/// widens the check: they type the same password.
fn captured() -> &'static Mutex<Vec<u8>> {
    use std::sync::OnceLock;
    static LOG: OnceLock<&'static Mutex<Vec<u8>>> = OnceLock::new();
    LOG.get_or_init(|| {
        let log: &'static Mutex<Vec<u8>> = Box::leak(Box::new(Mutex::new(Vec::new())));
        struct Writer(&'static Mutex<Vec<u8>>);
        impl io::Write for Writer {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || Writer(log))
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("another global tracing subscriber in the test binary");
        log
    })
}

/// Runs `f`, and returns the log written meanwhile (by any test).
async fn logged<F: std::future::Future>(f: F) -> (F::Output, String) {
    let log = captured();
    let start = log.lock().unwrap().len();
    let result = f.await;
    let text = String::from_utf8_lossy(&log.lock().unwrap()[start..]).into_owned();
    (result, text)
}

#[test]
fn lines_parse_as_libpolkit_agent_reads_them() {
    assert_eq!(
        Line::parse("PAM_PROMPT_ECHO_OFF Password: \n"),
        Line::Prompt {
            text: "Password: ".into(),
            echo: false
        }
    );
    assert_eq!(
        Line::parse("PAM_PROMPT_ECHO_ON Login: "),
        Line::Prompt {
            text: "Login: ".into(),
            echo: true
        }
    );
    assert_eq!(
        Line::parse("PAM_ERROR_MSG a\\nb"),
        Line::Error("a\nb".into())
    );
    assert_eq!(Line::parse("PAM_TEXT_INFO hi"), Line::Info("hi".into()));
    assert_eq!(Line::parse("SUCCESS\n"), Line::Success);
    assert_eq!(Line::parse("FAILURE\n"), Line::Failure);
    // A line the protocol does not have ends the session, as in libpolkit.
    assert_eq!(Line::parse("BOGUS"), Line::Failure);
}

#[test]
fn unescape_undoes_g_strescape() {
    assert_eq!(unescape(r#"a\tb\\c\"d"#), "a\tb\\c\"d");
    // Octal, as g_strescape writes bytes past ASCII: "é" is \303\251.
    assert_eq!(unescape(r"caf\303\251"), "café");
    assert_eq!(unescape(r"\b\f\r\v"), "\u{8}\u{c}\r\u{b}");
    // An unknown escape is the character; a trailing backslash stays.
    assert_eq!(unescape(r"\q\"), "q\\");
}

#[tokio::test]
async fn a_right_password_authenticates_and_is_never_published_or_logged() {
    let fake = Fake::new(Script::Password);
    let (hub, agent) = agent(fake.clone(), 3);
    let (outcome, log) = logged(async {
        let run = tokio::spawn({
            let agent = agent.clone();
            async move { agent.authenticate(pkexec_request(vec![0, 1000])).await }
        });
        let r = until(&hub, |_| true).await;
        let id = r["id"].as_u64().unwrap();
        assert!(agent.shown(id));
        assert!(agent.visible(id, true));
        let r = until(&hub, prompting).await;
        assert_eq!(r["prompt"], json!({ "text": "Password: ", "echo": false }));
        assert!(agent.respond(id, Secret::new(PASSWORD.into())));
        // Every value of the part until the request ends.
        while !run.is_finished() {
            assert!(!part(&hub).to_string().contains(PASSWORD));
            tokio::task::yield_now().await;
        }
        run.await.unwrap()
    })
    .await;
    assert_eq!(outcome, Outcome::Authenticated);
    assert_eq!(part(&hub)["requests"], json!([]));
    assert!(*fake.cookies_ok.lock().unwrap());
    assert!(
        !log.contains(PASSWORD),
        "the password is in the log:\n{log}"
    );
    assert!(!log.contains(COOKIE), "the cookie is in the log:\n{log}");
    assert!(log.contains("authenticated"), "log:\n{log}");
}

#[tokio::test]
async fn the_view_names_pkexec_its_command_and_puts_the_user_first() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let run = tokio::spawn({
        let agent = agent.clone();
        async move {
            agent
                .authenticate(pkexec_request(vec![0, 1001, 1000]))
                .await
        }
    });
    let r = until(&hub, |_| true).await;
    // pkexec is the caller; its subject is the shell that ran it.
    assert_eq!(r["program"], "pkexec");
    assert_eq!(r["pid"], 10);
    assert_eq!(r["commandLine"], "/bin/bash -c true");
    assert_eq!(
        r["message"],
        "Authentication is needed to run `/bin/bash' as the super user"
    );
    // polkit.* and what the card shows itself are not hint lines.
    assert_eq!(r["details"], json!([]));
    assert_eq!(r["uid"], 1000);
    assert_eq!(
        r["identities"],
        json!([
            { "uid": 1000, "name": "caleb", "realName": "Caleb Stewart" },
            { "uid": 0, "name": "root", "realName": "" },
            { "uid": 1001, "name": "alex", "realName": "Alex" },
        ])
    );
    assert_eq!(r["maxFailures"], 3);
    assert!(agent.cancel(r["id"].as_u64().unwrap()));
    assert_eq!(run.await.unwrap(), Outcome::Cancelled);
}

#[tokio::test]
async fn a_command_line_in_the_message_shows_only_in_the_command_box() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let command = "/run/current-system/sw/bin/nixos-rebuild switch --flake /home/caleb/git/stewos";
    // stewos.elevate's "Run as root: $(command_line) in $(directory)",
    // as polkitd expands it.
    let request = Request {
        action_id: "org.stewos.elevate".into(),
        message: format!("Run as root: {command} in /home/caleb/git/stewos"),
        icon_name: "".into(),
        details: HashMap::from([
            ("polkit.caller-pid".into(), "10".into()),
            ("polkit.subject-pid".into(), "20".into()),
            ("command_line".into(), command.into()),
            ("directory".into(), "/home/caleb/git/stewos".into()),
        ]),
        cookie: COOKIE.into(),
        uids: vec![1000],
    };
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(request).await }
    });
    let r = until(&hub, |_| true).await;
    assert_eq!(
        r["message"],
        "Run as root: the command below in /home/caleb/git/stewos"
    );
    assert_eq!(r["commandLine"], command);
    agent.cancel(r["id"].as_u64().unwrap());
    assert_eq!(run.await.unwrap(), Outcome::Cancelled);
}

#[test]
fn a_message_without_the_command_line_is_unchanged() {
    // pkexec's: the program, not the command line.
    let pkexec = "Authentication is needed to run `/bin/bash' as the super user";
    assert_eq!(message_without(pkexec, "/bin/bash -c true"), pkexec);
    assert_eq!(message_without("Mount T7", ""), "Mount T7");
    assert_eq!(message_without("Run  now", " "), "Run  now");
    // Every occurrence goes.
    assert_eq!(
        message_without("Run ls -l, then ls -l", "ls -l"),
        "Run the command below, then the command below"
    );
}

#[test]
fn a_short_command_inside_a_word_or_path_stays() {
    // stewos.elevate running `id` in /home/david.
    assert_eq!(
        message_without("Run as root: id in /home/david", "id"),
        "Run as root: the command below in /home/david"
    );
    assert_eq!(
        message_without("Run ./id or idle", "id"),
        "Run ./id or idle"
    );
    assert_eq!(message_without("Run id.sh", "id"), "Run id.sh");
    assert_eq!(
        message_without("Run `id`.", "id"),
        "Run `the command below`."
    );
    assert_eq!(message_without("id", "id"), "the command below");
    // The longer command that starts with this one is not this one.
    assert_eq!(
        message_without("Run /bin/ls-all", "/bin/ls"),
        "Run /bin/ls-all"
    );
}

#[tokio::test]
async fn an_app_request_names_its_subject_and_keeps_other_details() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let request = Request {
        action_id: "org.freedesktop.udisks2.filesystem-mount".into(),
        message: "Authentication is required to mount T7".into(),
        icon_name: "drive-removable-media".into(),
        details: HashMap::from([
            ("polkit.caller-pid".into(), "999".into()),
            ("polkit.subject-pid".into(), "30".into()),
            ("drive".into(), "Samsung T7".into()),
            ("device".into(), "/dev/sda1".into()),
        ]),
        cookie: COOKIE.into(),
        uids: vec![1000],
    };
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(request).await }
    });
    let r = until(&hub, |_| true).await;
    assert_eq!(r["program"], "gnome-disks");
    assert_eq!(r["iconName"], "drive-removable-media");
    assert_eq!(r["commandLine"], "");
    assert_eq!(
        r["details"],
        json!([["device", "/dev/sda1"], ["drive", "Samsung T7"]])
    );
    agent.cancel(r["id"].as_u64().unwrap());
    assert_eq!(run.await.unwrap(), Outcome::Cancelled);
}

#[tokio::test]
async fn a_helper_request_with_a_command_names_its_subject() {
    // A root helper (the caller) runs a command for its client (the
    // subject): it sends `command_line` but, unlike pkexec, no `program`.
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let mut request = pkexec_request(vec![1000]);
    request.details.remove("program");
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(request).await }
    });
    let r = until(&hub, |_| true).await;
    assert_eq!(r["program"], "zsh");
    assert_eq!(r["pid"], 20);
    assert_eq!(r["commandLine"], "/bin/bash -c true");
    agent.cancel(r["id"].as_u64().unwrap());
    assert_eq!(run.await.unwrap(), Outcome::Cancelled);
}

#[tokio::test]
async fn a_wrong_password_counts_a_failure_and_asks_again() {
    let fake = Fake::new(Script::Password);
    let (hub, agent) = agent(fake.clone(), 3);
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(pkexec_request(vec![1000])).await }
    });
    let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
    agent.shown(id);
    agent.visible(id, true);
    until(&hub, prompting).await;
    agent.respond(id, Secret::new(WRONG.into()));
    let r = until(&hub, |r| r["failures"] == 1 && prompting(r)).await;
    assert_eq!(r["error"], "");
    agent.respond(id, Secret::new(PASSWORD.into()));
    assert_eq!(run.await.unwrap(), Outcome::Authenticated);
    assert_eq!(fake.opened(), vec!["caleb", "caleb"]);
}

#[tokio::test]
async fn too_many_failures_fail_the_request() {
    let fake = Fake::new(Script::Password);
    let (hub, agent) = agent(fake.clone(), 2);
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(pkexec_request(vec![1000])).await }
    });
    let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
    agent.shown(id);
    agent.visible(id, true);
    until(&hub, prompting).await;
    agent.respond(id, Secret::new(WRONG.into()));
    until(&hub, |r| r["failures"] == 1 && prompting(r)).await;
    agent.respond(id, Secret::new(WRONG.into()));
    assert_eq!(
        run.await.unwrap(),
        Outcome::Failed("2 failed attempts".into())
    );
    assert_eq!(fake.opened().len(), 2);
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test]
async fn pam_info_and_errors_reach_the_card() {
    let (hub, agent) = agent(Fake::new(Script::Chatty), 3);
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(pkexec_request(vec![1000])).await }
    });
    let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
    agent.shown(id);
    agent.visible(id, true);
    let r = until(&hub, prompting).await;
    assert_eq!(r["info"], "Place your finger\tnow");
    assert_eq!(r["error"], "Reader \"busy\"");
    // A response clears both.
    agent.respond(id, Secret::new(PASSWORD.into()));
    assert_eq!(run.await.unwrap(), Outcome::Authenticated);
}

#[tokio::test]
async fn picking_another_identity_starts_a_helper_for_them() {
    let fake = Fake::new(Script::Password);
    let (hub, agent) = agent(fake.clone(), 3);
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(pkexec_request(vec![1000, 1001])).await }
    });
    let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
    agent.shown(id);
    agent.visible(id, true);
    until(&hub, prompting).await;
    // One that polkitd did not offer is ignored.
    agent.pick(id, 4242);
    agent.pick(id, 1001);
    let r = until(&hub, |r| r["uid"] == 1001 && prompting(r)).await;
    assert_eq!(r["failures"], 0);
    agent.respond(id, Secret::new(PASSWORD.into()));
    assert_eq!(run.await.unwrap(), Outcome::Authenticated);
    assert_eq!(fake.opened(), vec!["caleb", "alex"]);
}

#[tokio::test]
async fn polkitd_withdrawing_cancels_quietly() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(pkexec_request(vec![1000])).await }
    });
    let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
    agent.shown(id);
    agent.visible(id, true);
    until(&hub, prompting).await;
    assert!(!agent.cancel_cookie("another"));
    assert!(agent.cancel_cookie(COOKIE));
    assert_eq!(run.await.unwrap(), Outcome::Cancelled);
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test]
async fn only_a_request_on_screen_talks_to_pam() {
    let fake = Fake::new(Script::Password);
    let (hub, agent) = agent(fake.clone(), 3);
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(pkexec_request(vec![1000])).await }
    });
    let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
    // Listed by the shell, but held back (the lock, another card): no
    // helper, so no fingerprint reader wakes for it.
    agent.shown(id);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(fake.opened().is_empty());
    // A response with nothing asked is dropped.
    agent.respond(id, Secret::new(PASSWORD.into()));
    agent.visible(id, true);
    until(&hub, prompting).await;
    assert_eq!(fake.opened().len(), 1);
    // Out of sight mid-prompt: the session ends, uncounted.
    agent.visible(id, false);
    let r = until(&hub, |r| r["prompt"].is_null()).await;
    assert_eq!(r["failures"], 0);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(fake.opened().len(), 1);
    // Back: a new one.
    agent.visible(id, true);
    until(&hub, prompting).await;
    assert_eq!(fake.opened().len(), 2);
    agent.respond(id, Secret::new(PASSWORD.into()));
    assert_eq!(run.await.unwrap(), Outcome::Authenticated);
}

#[tokio::test]
async fn on_screen_before_shown_counts_as_shown() {
    let fake = Fake::new(Script::Password);
    let (hub, agent) = agent(fake.clone(), 3);
    let run = tokio::spawn({
        let agent = agent.clone();
        async move { agent.authenticate(pkexec_request(vec![1000])).await }
    });
    let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
    agent.visible(id, true);
    agent.shown(id);
    until(&hub, prompting).await;
    agent.respond(id, Secret::new(PASSWORD.into()));
    assert_eq!(run.await.unwrap(), Outcome::Authenticated);
}

#[tokio::test]
async fn polkitd_going_away_ends_every_request() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let runs: Vec<_> = (0..2)
        .map(|_| {
            let agent = agent.clone();
            tokio::spawn(async move { agent.authenticate(pkexec_request(vec![1000])).await })
        })
        .collect();
    for _ in 0..200 {
        if part(&hub)["requests"].as_array().map_or(0, Vec::len) == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(agent.cancel_all(), 2);
    for run in runs {
        assert_eq!(run.await.unwrap(), Outcome::Cancelled);
    }
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test(start_paused = true)]
async fn a_request_no_shell_shows_fails() {
    let fake = Fake::new(Script::Password);
    let (hub, agent) = agent(fake.clone(), 3);
    let outcome = agent.authenticate(pkexec_request(vec![1000])).await;
    assert!(matches!(outcome, Outcome::Failed(_)));
    // The helper was never started: nothing to answer.
    assert!(fake.opened().is_empty());
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test]
async fn a_request_with_no_identity_fails_at_once() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let outcome = agent.authenticate(pkexec_request(vec![])).await;
    assert!(matches!(outcome, Outcome::Failed(_)));
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test]
async fn the_part_says_whether_the_agent_is_registered() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    assert_eq!(part(&hub)["agent"], "registered");
    agent.set_status(Status::Taken(Some("hyprpolkitagent".into())));
    assert_eq!(part(&hub)["agent"], "taken");
    assert_eq!(part(&hub)["other"], "hyprpolkitagent");
}

#[tokio::test]
async fn respond_errors_never_quote_what_was_typed() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let mut registry = crate::rpc::Registry::new();
    rpc::register(&mut registry, agent.clone());
    for params in [
        json!({ "id": "seven", "text": PASSWORD }),
        json!({ "id": 1, "text": PASSWORD, "extra": PASSWORD }),
        json!({ "text": PASSWORD }),
        json!([1, PASSWORD]),
        json!({ "id": 1, "text": [PASSWORD] }),
    ] {
        let err = registry.call("polkit.respond", params).await.unwrap_err();
        let shown = format!("{err} {err:?}");
        assert!(!shown.contains(PASSWORD), "{shown}");
    }
    // A request that is gone is not found, without the text either.
    let err = registry
        .call("polkit.respond", json!({ "id": 99, "text": PASSWORD }))
        .await
        .unwrap_err();
    assert!(!format!("{err:?}").contains(PASSWORD));
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test]
async fn a_reply_ends_at_its_first_newline() {
    let (agent_side, helper_side) = tokio::io::duplex(4096);
    let (ar, aw) = tokio::io::split(agent_side);
    let mut session = Session::start(ar, aw, None, Some("caleb"), COOKIE)
        .await
        .unwrap();
    session.reply("abc\nSUCCESS").await.unwrap();
    drop(session);
    let mut lines = BufReader::new(helper_side).lines();
    assert_eq!(lines.next_line().await.unwrap().unwrap(), "caleb");
    assert_eq!(lines.next_line().await.unwrap().unwrap(), COOKIE);
    assert_eq!(lines.next_line().await.unwrap().unwrap(), "abc");
}

#[test]
fn wipe_zeroes_and_empties() {
    let mut s = String::from("secret");
    wipe(&mut s);
    assert!(s.is_empty());
}

/// BeginAuthentication over D-Bus: a dismissed request is polkit's
/// `Cancelled` error, as polkitd expects of an agent.
#[tokio::test]
async fn begin_authentication_over_dbus_answers_cancelled() {
    use crate::notifications::tests::{connect, private_bus};
    let Some((_dir, _daemon, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let server = connect(&address).await;
    server
        .object_server()
        .at(dbus::PATH, dbus::Interface(agent.clone()))
        .await
        .unwrap();
    let client = connect(&address).await;
    let identities: Vec<(&str, HashMap<&str, zbus::zvariant::Value>)> =
        vec![("unix-user", HashMap::from([("uid", 1000u32.into())]))];
    let details: HashMap<&str, &str> = HashMap::from([("polkit.subject-pid", "30")]);
    let call = tokio::spawn({
        let client = client.clone();
        let name = server.unique_name().unwrap().to_owned();
        async move {
            client
                .call_method(
                    Some(name),
                    dbus::PATH,
                    Some("org.freedesktop.PolicyKit1.AuthenticationAgent"),
                    "BeginAuthentication",
                    &("a.b.c", "Message", "", details, COOKIE, identities),
                )
                .await
        }
    });
    let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
    agent.shown(id);
    agent.visible(id, true);
    until(&hub, prompting).await;
    client
        .call_method(
            Some(server.unique_name().unwrap().to_owned()),
            dbus::PATH,
            Some("org.freedesktop.PolicyKit1.AuthenticationAgent"),
            "CancelAuthentication",
            &(COOKIE,),
        )
        .await
        .unwrap();
    let err = call.await.unwrap().unwrap_err();
    match err {
        zbus::Error::MethodError(name, _, _) => {
            assert_eq!(name.as_str(), "org.freedesktop.PolicyKit1.Error.Cancelled")
        }
        other => panic!("not a method error: {other}"),
    }
}

/// systemd as the agent sees it: units it has, and the lookups asked.
struct FakeUnits {
    known: HashMap<&'static str, &'static str>,
    /// Never answer.
    stall: bool,
    asked: Mutex<Vec<String>>,
}

impl FakeUnits {
    fn new(known: &[(&'static str, &'static str)], stall: bool) -> Arc<Self> {
        Arc::new(Self {
            known: known.iter().copied().collect(),
            stall,
            asked: Mutex::new(Vec::new()),
        })
    }
}

impl Units for FakeUnits {
    fn description<'a>(&'a self, name: &'a str) -> BoxFuture<'a, zbus::Result<Option<String>>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(name.to_owned());
            if self.stall {
                std::future::pending::<()>().await;
            }
            Ok(self.known.get(name).map(|d| d.to_string()))
        })
    }
}

fn unit_request(unit: &str, verb: &str, transient: bool) -> Request {
    let message = if transient {
        "Authentication is required to start transient unit '$(unit)'."
    } else {
        "Authentication is required to $(verb) '$(unit)'."
    };
    Request {
        action_id: unit::ACTION.into(),
        message: format!("Authentication is required to {verb} '{unit}'."),
        icon_name: "".into(),
        details: HashMap::from([
            ("polkit.caller-pid".into(), "1".into()),
            ("polkit.subject-pid".into(), "30".into()),
            ("polkit.message".into(), message.into()),
            ("polkit.gettext_domain".into(), "systemd".into()),
            ("unit".into(), unit.into()),
            ("verb".into(), verb.into()),
        ]),
        cookie: COOKIE.into(),
        uids: vec![1000],
    }
}

#[tokio::test]
async fn a_unit_job_shows_the_units_description_from_systemd() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let units = FakeUnits::new(&[("tailscaled.service", "Tailscale node agent")], false);
    agent.attach_units(units.clone());
    let run = tokio::spawn({
        let agent = agent.clone();
        async move {
            agent
                .authenticate(unit_request("tailscaled.service", "restart", false))
                .await
        }
    });
    let r = until(&hub, |r| r["unit"]["description"] != "").await;
    assert_eq!(
        r["unit"],
        json!({
            "name": "tailscaled.service",
            "verb": "restart",
            "description": "Tailscale node agent",
            "transient": false,
        })
    );
    // The box carries them: no hint lines.
    assert_eq!(r["details"], json!([]));
    assert_eq!(*units.asked.lock().unwrap(), vec!["tailscaled.service"]);
    let id = r["id"].as_u64().unwrap();
    agent.shown(id);
    agent.visible(id, true);
    until(&hub, prompting).await;
    agent.respond(id, Secret::new(PASSWORD.into()));
    assert_eq!(run.await.unwrap(), Outcome::Authenticated);
}

#[tokio::test]
async fn a_transient_unit_is_not_looked_up() {
    let (hub, agent) = agent(Fake::new(Script::Password), 3);
    let units = FakeUnits::new(&[], false);
    agent.attach_units(units.clone());
    let run = tokio::spawn({
        let agent = agent.clone();
        async move {
            agent
                .authenticate(unit_request("run-p48213-i5512.service", "start", true))
                .await
        }
    });
    let r = until(&hub, |_| true).await;
    assert_eq!(r["unit"]["transient"], true);
    assert_eq!(r["unit"]["description"], "");
    // run0's argv is not trusted: no command.
    assert_eq!(r["commandLine"], "");
    let id = r["id"].as_u64().unwrap();
    agent.shown(id);
    agent.visible(id, true);
    until(&hub, prompting).await;
    assert!(units.asked.lock().unwrap().is_empty());
    agent.cancel(id);
    assert_eq!(run.await.unwrap(), Outcome::Cancelled);
}

#[tokio::test]
async fn a_unit_systemd_lacks_or_a_slow_lookup_leaves_the_name_alone() {
    for stall in [false, true] {
        let (hub, agent) = agent(Fake::new(Script::Password), 3);
        agent.attach_units(FakeUnits::new(&[], stall));
        let run = tokio::spawn({
            let agent = agent.clone();
            async move {
                agent
                    .authenticate(unit_request("nope.service", "start", false))
                    .await
            }
        });
        let id = until(&hub, |_| true).await["id"].as_u64().unwrap();
        // The card is not held back by the lookup.
        agent.shown(id);
        agent.visible(id, true);
        let r = until(&hub, prompting).await;
        assert_eq!(r["unit"]["name"], "nope.service");
        assert_eq!(r["unit"]["description"], "");
        if stall {
            // Past the bound, the request carries on as it is.
            tokio::time::sleep(unit::LOOKUP_TIMEOUT + Duration::from_millis(50)).await;
            assert_eq!(until(&hub, prompting).await["unit"]["description"], "");
        }
        agent.respond(id, Secret::new(PASSWORD.into()));
        assert_eq!(run.await.unwrap(), Outcome::Authenticated);
    }
}

#[test]
fn only_unit_jobs_have_a_unit() {
    let r = unit_request("foo.service", "stop", false);
    let u = Unit::from_request(&r.action_id, &r.details).unwrap();
    assert_eq!((u.name.as_str(), u.verb.as_str()), ("foo.service", "stop"));
    assert!(!u.transient);
    assert!(Unit::from_request("org.freedesktop.policykit.exec", &r.details).is_none());
    let mut no_unit = r.details.clone();
    no_unit.remove("unit");
    assert!(Unit::from_request(unit::ACTION, &no_unit).is_none());
    let p = pkexec_request(vec![1000]);
    assert!(Unit::from_request(&p.action_id, &p.details).is_none());
}
