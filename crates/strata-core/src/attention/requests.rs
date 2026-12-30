//! Hosted agents' permission requests and questions → the attention router.
//!
//! A hosted agent that waits on the user has requests in the `agentRequests`
//! part (see `agents::requests`). This turns them into toasts, one
//! notification per agent at most:
//!
//! - A permission request toasts with **Allow** and **Deny**. It has no
//!   timeout. "Always allow" is never on a toast: it needs the context the
//!   inbox and the agent window give.
//! - **Allow is only offered for what the toast shows whole.** The user must
//!   have seen everything the tool would run. A request whose input was cut
//!   short for display (`truncated`), is too long for the toast, is spread
//!   over more than the toast shows, or is for a tool whose input the toast
//!   does not spell out (an edit's contents, say) gets **Deny** and **Open**
//!   only. Open takes the user to the agent window, which shows the input in
//!   full.
//! - A question has no buttons: clicking the toast opens the conversation.
//! - A plan (`ExitPlanMode`) toasts with **Keep planning** and **Open**,
//!   never Allow: a plan is approved only in the agent window, where Open
//!   goes.
//! - A design request (the agent wants to show a design) does not toast.
//!   An agent opens a design only in plan mode, and the design is approved
//!   with the plan, so the plan's toast (`ExitPlanMode`) stands for it: one
//!   toast a round, not "wants to show a design" and then "has a plan for
//!   you". The request waits on its card in the agent window, where the
//!   plan toast's Open goes.
//! - Several requests from one agent fold into one toast ("flaky-test: 3
//!   requests"). It shows the oldest, and Allow and Deny answer that one;
//!   the toast then moves on to the next.
//! - Clicking the toast (its `default` action) opens the project's agent
//!   window on that session.
//! - **A message that project intake wants to send** (`agents::intake_waiting`)
//!   toasts like a question: its turn waits on its card. It has no buttons,
//!   and says which project's intake and which session, not what it says:
//!   the text is read, and sent or declined, in the project's tab, where a
//!   click goes. While the same conversation has requests too, their toast
//!   stands, and the message's follows it. A GitHub change that waits for
//!   approval holds nothing up, and does not toast.
//! - A request answered anywhere leaves the part, and the toast goes with
//!   it. Dismissing a toast (×) silences it until a new request arrives.
//!
//! What the agent wrote (the agent's name, the command, the question) is
//! plain text all the way to the screen: the notification is not markup.
//! Agents in hook-watched terminals are not here; `attention::agents` takes
//! them.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{broadcast, mpsc};

use crate::agents::intake_waiting::WaitingMessage;
use crate::agents::messages::text::{clean_input, draws_whole};
use crate::agents::requests::{AnswerParams, Decision, RequestInfo};
use crate::agents::AgentService;
use crate::notifications::{Action, Incoming, Notifications, Outcome, Sink, Timeout};
use crate::state::StateHub;

/// The most characters of an input a toast shows whole.
const FIT_CHARS: usize = 160;
/// The most lines of an input a toast shows whole.
const FIT_LINES: usize = 5;

/// The tools whose input the toast spells out, with the input fields that
/// are not what the call does (they do not change what is allowed). A tool
/// not here, or an input with any other field, is not shown whole: the
/// command is not the whole of `Bash` with `dangerouslyDisableSandbox`.
fn shown_fields(tool: &str) -> Option<&'static [&'static str]> {
    match tool {
        "Bash" => Some(&["command", "description", "timeout", "run_in_background"]),
        "Read" => Some(&["file_path", "offset", "limit"]),
        "WebFetch" => Some(&["url", "prompt"]),
        "WebSearch" => Some(&["query"]),
        _ => None,
    }
}

/// Why a permission request cannot be allowed from a toast, if it cannot.
fn withheld(r: &RequestInfo) -> Option<&'static str> {
    if r.truncated {
        return Some("Cut short for display. Open it to see all of it.");
    }
    let (Some(fields), Some(target)) = (shown_fields(&r.tool), r.target.as_deref()) else {
        return Some("Open it to see the whole request before allowing.");
    };
    let plain_input = r
        .input
        .as_object()
        .is_some_and(|input| input.keys().all(|k| fields.contains(&k.as_str())));
    if !plain_input {
        return Some("Open it to see the whole request before allowing.");
    }
    // What the toast draws must be what runs: no characters it does not
    // draw (controls, zero-width and other invisible ones), that draw the
    // rest in another order (bidi) or on lines not counted here (the
    // Unicode line and paragraph separators).
    if r.hidden_chars || !draws_whole(target) {
        return Some("Has characters a toast cannot show. Open it to see all of it.");
    }
    if target.chars().count() > FIT_CHARS || target.lines().count() > FIT_LINES {
        return Some("Too long to show here. Open it before allowing.");
    }
    None
}

/// `text` cut to `max` characters.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max).collect();
    cut.push('…');
    cut
}

/// The notification for one agent's requests, oldest first, and the one
/// request it offers Allow for, if any.
fn incoming(requests: &[&RequestInfo], replaces: Option<u32>) -> (Incoming, Option<i64>) {
    let first = requests[0];
    let name = &first.agent_name;
    let question = first.kind == "question";
    let plan = first.kind == "plan";
    let summary = if requests.len() > 1 {
        format!("{name}: {} requests", requests.len())
    } else if question {
        format!("{name} has a question")
    } else if plan {
        format!("{name} has a plan for you")
    } else if first.tool == "Bash" {
        format!("{name} wants to run Bash")
    } else {
        format!("{name} wants to use {}", first.tool)
    };

    let mut actions = vec![Action {
        key: "default".into(),
        label: if question {
            "click to answer"
        } else {
            "click to open"
        }
        .into(),
    }];
    let mut allowable = None;
    let body;
    if question {
        body = cut(&clean_input(&first.summary), FIT_CHARS);
    } else if plan {
        // Approved only in the agent window (#378): Open goes there.
        body = format!(
            "{}\nApprove it in the agent window.",
            cut(&clean_input(&first.summary), FIT_CHARS)
        );
        actions.push(Action {
            key: format!("deny:{}", first.id),
            label: "Keep planning".into(),
        });
        actions.push(Action {
            key: "open".into(),
            label: "Open".into(),
        });
    } else {
        let shown = clean_input(first.target.as_deref().unwrap_or(&first.summary));
        match withheld(first) {
            None => {
                body = shown;
                allowable = Some(first.id);
                actions.push(Action {
                    key: format!("allow:{}", first.id),
                    label: "Allow".into(),
                });
                actions.push(Action {
                    key: format!("deny:{}", first.id),
                    label: "Deny".into(),
                });
            }
            Some(why) => {
                body = format!("{}\n{why}", cut(&shown, FIT_CHARS));
                actions.push(Action {
                    key: format!("deny:{}", first.id),
                    label: "Deny".into(),
                });
                actions.push(Action {
                    key: "open".into(),
                    label: "Open".into(),
                });
            }
        }
    }

    let mut n = Incoming::agent(
        first.project.clone(),
        first.project_name.as_deref(),
        summary,
        body,
    );
    n.actions = actions;
    n.timeout = Timeout::Never;
    // Invoking Allow or Deny hides the toast without closing the
    // notification: the next request takes it over, or it is withdrawn once
    // the answer has been recorded.
    n.resident = true;
    n.request = true;
    n.replaces = replaces;
    (n, allowable)
}

/// The notification for a message intake wants to send.
fn message_incoming(m: &WaitingMessage, replaces: Option<u32>) -> Incoming {
    let mut n = Incoming::agent(
        m.project.clone(),
        m.project_name.as_deref(),
        format!("{} wants to send a message", m.agent_name),
        format!(
            "Message to {}. Open it to read it, and to send or decline it.",
            cut(&clean_input(&m.to), FIT_CHARS)
        ),
    );
    n.actions = vec![Action {
        key: "default".into(),
        label: "click to open".into(),
    }];
    n.timeout = Timeout::Never;
    n.resident = true;
    n.request = true;
    n.replaces = replaces;
    n
}

/// What the bridge asks the daemon to do for a click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Answer { request: i64, decision: Decision },
    Open { agent: String },
}

struct Entry {
    /// The notification.
    id: u32,
    /// The agent's pending requests it was built from, oldest first.
    requests: Vec<i64>,
    /// The card of the message it was built from, when it has no requests.
    message: Option<u64>,
    /// The one request an Allow click may answer.
    allowable: Option<i64>,
    /// The notification is still open. A dismissed one is raised again only
    /// when a new request arrives.
    open: bool,
}

pub struct Bridge {
    router: Arc<Notifications>,
    sink: Sink,
    /// Agent id -> its notification.
    entries: HashMap<String, Entry>,
}

impl Bridge {
    pub fn new(router: Arc<Notifications>, sink: Sink) -> Self {
        Self {
            router,
            sink,
            entries: HashMap::new(),
        }
    }

    /// Brings the notifications in line with the pending requests (oldest
    /// first, as `agent.request.list` has them) and intake's messages.
    pub fn sync(&mut self, requests: &[RequestInfo], messages: &[WaitingMessage]) {
        let mut groups: Vec<(&str, Vec<&RequestInfo>)> = Vec::new();
        // Design requests are left to the plan's toast.
        for r in requests.iter().filter(|r| r.kind != "design") {
            match groups.iter_mut().find(|(agent, _)| *agent == r.agent) {
                Some((_, group)) => group.push(r),
                None => groups.push((&r.agent, vec![r])),
            }
        }

        let messages: Vec<&WaitingMessage> = messages
            .iter()
            .filter(|m| !groups.iter().any(|(agent, _)| *agent == m.agent))
            .collect();

        let gone: Vec<String> = self
            .entries
            .keys()
            .filter(|agent| !groups.iter().any(|(a, _)| a == agent))
            .filter(|agent| !messages.iter().any(|m| m.agent == **agent))
            .cloned()
            .collect();
        for agent in gone {
            if let Some(entry) = self.entries.remove(&agent) {
                if entry.open {
                    self.router.withdraw(entry.id);
                }
            }
        }

        for (agent, group) in groups {
            let ids: Vec<i64> = group.iter().map(|r| r.id).collect();
            let known = self.entries.get(agent);
            let renew = match known {
                None => true,
                Some(e) if e.requests == ids => false,
                // Still up: it changes in place (and shows again if an
                // action had hidden it). Dismissed: only a request it has
                // not seen brings it back.
                Some(e) => e.open || ids.iter().any(|i| !e.requests.contains(i)),
            };
            if !renew {
                continue;
            }
            let replaces = known.map(|e| e.id);
            let (n, allowable) = incoming(&group, replaces);
            self.notify(agent, n, ids, allowable, None);
        }

        for m in messages {
            let known = self.entries.get(&m.agent);
            if known.is_some_and(|e| e.message == Some(m.card)) {
                continue;
            }
            let n = message_incoming(m, known.map(|e| e.id));
            self.notify(&m.agent, n, Vec::new(), None, Some(m.card));
        }
    }

    fn notify(
        &mut self,
        agent: &str,
        n: Incoming,
        requests: Vec<i64>,
        allowable: Option<i64>,
        message: Option<u64>,
    ) {
        match self.router.notify(n, Some(self.sink.clone())) {
            Ok(id) => {
                let entry = Entry {
                    id,
                    requests,
                    message,
                    allowable,
                    open: true,
                };
                self.entries.insert(agent.to_owned(), entry);
            }
            Err(err) => {
                tracing::warn!("cannot notify for agent {agent}: {}", err.message);
            }
        }
    }

    /// Handles what the router says about one of our notifications.
    pub fn on_outcome(&mut self, id: u32, outcome: &Outcome) -> Option<Effect> {
        let (agent, entry) = self.entries.iter_mut().find(|(_, e)| e.id == id)?;
        match outcome {
            Outcome::Action(key) => match key.split_once(':') {
                None if key == "default" || key == "open" => Some(Effect::Open {
                    agent: agent.clone(),
                }),
                // Only for what the toast offered it for, whatever key
                // arrives.
                Some(("allow", n)) => {
                    let request = n.parse().ok().filter(|r| entry.allowable == Some(*r))?;
                    Some(Effect::Answer {
                        request,
                        decision: Decision::Allow,
                    })
                }
                Some(("deny", n)) => {
                    let request = n.parse().ok().filter(|r| entry.requests.contains(r))?;
                    Some(Effect::Answer {
                        request,
                        decision: Decision::Deny,
                    })
                }
                _ => None,
            },
            Outcome::Replied(_) => None,
            Outcome::Closed(_) => {
                // A close that crossed a replacement in the channel is for
                // the old content: the id is open again.
                if !self.router.is_open(id) {
                    entry.open = false;
                }
                None
            }
        }
    }
}

/// Runs the bridge for the daemon's lifetime.
pub async fn run(agents: Arc<AgentService>, hub: Arc<StateHub>, router: Arc<Notifications>) {
    // Subscribe before listing, so no change falls in between.
    let (mut updates, _) = hub.subscribe();
    let (sink, mut outcomes) = mpsc::unbounded_channel();
    let mut bridge = Bridge::new(router, sink);
    bridge.sync(&agents.list_requests(), &agents.waiting_messages());
    loop {
        tokio::select! {
            // Outcomes first: a click is handled before the part's change
            // it causes.
            biased;
            Some((id, outcome)) = outcomes.recv() => {
                let Some(effect) = bridge.on_outcome(id, &outcome) else { continue };
                let agents = agents.clone();
                tokio::spawn(async move {
                    match effect {
                        Effect::Answer { request, decision } => {
                            let params = AnswerParams {
                                id: request,
                                decision: Some(decision),
                                ..AnswerParams::default()
                            };
                            if let Err(err) = agents.answer_request(params).await {
                                tracing::warn!("cannot answer request {request}: {}", err.message);
                            }
                        }
                        Effect::Open { agent } => {
                            if let Err(err) = agents.open_window(Some(&agent), None) {
                                tracing::warn!("cannot open agent {agent}: {}", err.message);
                            }
                        }
                    }
                });
            }
            update = updates.recv() => match update {
                Ok(u) if u.part != "agentRequests" && u.part != "intake" => {}
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {
                    bridge.sync(&agents.list_requests(), &agents.waiting_messages());
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::state::Event;
    use crate::store::Store;

    struct Fixture {
        hub: Arc<StateHub>,
        bridge: Bridge,
        outcomes: mpsc::UnboundedReceiver<(u32, Outcome)>,
        events: broadcast::Receiver<Event>,
    }

    impl Fixture {
        fn new() -> Self {
            let hub = Arc::new(StateHub::new());
            let events = hub.events();
            let router = Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
            let (sink, outcomes) = mpsc::unbounded_channel();
            Self {
                bridge: Bridge::new(router, sink),
                hub,
                outcomes,
                events,
            }
        }

        fn history(&self) -> Vec<Value> {
            self.hub.snapshot().parts["notifications"]["history"]
                .as_array()
                .unwrap()
                .clone()
        }

        /// The `notifications.toast` events since the last call.
        fn toasts(&mut self) -> Vec<Value> {
            std::iter::from_fn(|| self.events.try_recv().ok())
                .filter(|e| e.method == "notifications.toast")
                .map(|e| e.params)
                .collect()
        }

        fn pump(&mut self) -> Vec<Effect> {
            let mut effects = Vec::new();
            while let Ok((id, outcome)) = self.outcomes.try_recv() {
                effects.extend(self.bridge.on_outcome(id, &outcome));
            }
            effects
        }

        fn click(&mut self, id: u32, key: &str) -> Vec<Effect> {
            self.bridge.router.invoke(id, key).unwrap();
            self.pump()
        }
    }

    fn request(id: i64, agent: &str, tool: &str, input: Value) -> RequestInfo {
        let target = input
            .get("command")
            .or_else(|| input.get("file_path"))
            .and_then(Value::as_str)
            .map(String::from);
        RequestInfo {
            id,
            agent: agent.into(),
            agent_name: "flaky-test".into(),
            session: "s".into(),
            tool_use_id: format!("toolu_{id}"),
            kind: "permission",
            summary: target.clone().unwrap_or_else(|| tool.into()),
            own_design: false,
            closed_design: None,
            tool: tool.into(),
            input,
            truncated: false,
            target,
            title: None,
            description: None,
            blocked_path: None,
            decision_reason: None,
            questions: Vec::new(),
            subagent: false,
            asked_at: 0,
            project: Some("1".into()),
            project_id: Some(1),
            project_name: Some("strata".into()),
            can_always_allow: true,
            hidden_chars: false,
        }
    }

    fn bash(id: i64, command: &str) -> RequestInfo {
        request(id, "a", "Bash", json!({ "command": command }))
    }

    fn keys(toast: &Value) -> Vec<String> {
        toast["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["key"].as_str().unwrap().to_owned())
            .collect()
    }

    #[tokio::test]
    async fn a_permission_toasts_with_allow_and_deny_and_never_times_out() {
        let mut f = Fixture::new();
        f.bridge.sync(&[bash(7, "cargo test")], &[]);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        let t = &toasts[0];
        assert_eq!(t["summary"], "flaky-test wants to run Bash");
        assert_eq!(t["body"], "cargo test");
        assert_eq!(t["source"], "agent");
        assert_eq!(t["request"], true);
        assert_eq!(t["timeoutMs"], Value::Null);
        // No "always allow", ever.
        assert_eq!(keys(t), ["default", "allow:7", "deny:7"]);
        assert_eq!(f.history()[0]["request"], true);
    }

    #[tokio::test]
    async fn the_toast_goes_when_the_request_is_answered_elsewhere() {
        let mut f = Fixture::new();
        f.bridge.sync(&[bash(7, "ls")], &[]);
        let id = f.toasts()[0]["id"].as_u64().unwrap() as u32;
        assert!(f.bridge.router.is_open(id));
        f.bridge.sync(&[], &[]);
        assert!(!f.bridge.router.is_open(id));
        assert!(f.history().is_empty());
    }

    #[tokio::test]
    async fn requests_from_one_agent_fold_into_one_toast_that_moves_on() {
        let mut f = Fixture::new();
        f.bridge.sync(&[bash(1, "ls")], &[]);
        let id = f.toasts()[0]["id"].as_u64().unwrap() as u32;
        f.bridge
            .sync(&[bash(1, "ls"), bash(2, "pwd"), bash(3, "date")], &[]);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0]["id"], id);
        assert_eq!(toasts[0]["summary"], "flaky-test: 3 requests");
        // The oldest is shown, and is what Allow answers.
        assert_eq!(toasts[0]["body"], "ls");
        assert_eq!(keys(&toasts[0]), ["default", "allow:1", "deny:1"]);
        assert_eq!(f.history().len(), 1);

        // Allow answers the oldest; once it has left, the toast moves on
        // and shows again, though the click hid it.
        assert_eq!(
            f.click(id, "allow:1"),
            [Effect::Answer {
                request: 1,
                decision: Decision::Allow
            }]
        );
        f.bridge.sync(&[bash(2, "pwd"), bash(3, "date")], &[]);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0]["id"], id);
        assert_eq!(toasts[0]["summary"], "flaky-test: 2 requests");
        assert_eq!(toasts[0]["body"], "pwd");

        f.bridge.sync(&[bash(3, "date")], &[]);
        assert_eq!(f.toasts()[0]["summary"], "flaky-test wants to run Bash");
    }

    fn design(id: i64) -> RequestInfo {
        let mut d = request(id, "a", "mcp__strata__design_open", json!({}));
        d.kind = "design";
        d.summary = "Open design settings.html".into();
        d.target = Some(".strata/design/settings.html".into());
        d.can_always_allow = false;
        d
    }

    fn plan(id: i64) -> RequestInfo {
        let mut p = request(id, "a", "ExitPlanMode", json!({"plan": "# Ship it"}));
        p.kind = "plan";
        p.summary = "Plan: Ship it".into();
        p.target = Some(".strata/design/plan.html".into());
        p.can_always_allow = false;
        p
    }

    #[tokio::test]
    async fn a_design_then_its_plan_raise_one_toast() {
        let mut f = Fixture::new();
        // design_open in plan mode: the request waits on its card, quietly.
        f.bridge.sync(&[design(5)], &[]);
        assert!(f.toasts().is_empty());
        assert!(f.history().is_empty());
        // ExitPlanMode: one toast, the plan's.
        f.bridge.sync(&[design(5), plan(6)], &[]);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0]["summary"], "flaky-test has a plan for you");
        assert_eq!(keys(&toasts[0]), ["default", "deny:6", "open"]);
        // Keep planning: the design request may stay, the toast goes with
        // the plan.
        f.bridge.sync(&[design(5)], &[]);
        assert!(f.toasts().is_empty());
        assert!(f.history().is_empty());
        // Another request of the agent's still toasts, alone.
        f.bridge.sync(&[design(5), bash(7, "ls")], &[]);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0]["summary"], "flaky-test wants to run Bash");
        // And folds with the next plan.
        f.bridge.sync(&[design(5), bash(7, "ls"), plan(8)], &[]);
        assert_eq!(f.toasts()[0]["summary"], "flaky-test: 2 requests");
        assert_eq!(f.history().len(), 1);
    }

    #[tokio::test]
    async fn a_plan_toasts_with_keep_planning_and_open_never_allow() {
        let mut f = Fixture::new();
        f.bridge.sync(&[plan(6)], &[]);
        let t = f.toasts().remove(0);
        assert_eq!(t["summary"], "flaky-test has a plan for you");
        assert_eq!(t["body"], "Plan: Ship it\nApprove it in the agent window.");
        assert_eq!(keys(&t), ["default", "deny:6", "open"]);
        let id = t["id"].as_u64().unwrap() as u32;
        assert_eq!(
            f.click(id, "deny:6"),
            [Effect::Answer {
                request: 6,
                decision: Decision::Deny
            }]
        );
    }

    #[tokio::test]
    async fn requests_of_other_agents_get_toasts_of_their_own() {
        let mut f = Fixture::new();
        let other = request(9, "b", "Bash", json!({ "command": "ls" }));
        f.bridge.sync(&[bash(1, "ls"), other], &[]);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 2);
        assert_ne!(toasts[0]["id"], toasts[1]["id"]);
    }

    #[tokio::test]
    async fn a_question_has_no_buttons_and_clicking_opens_the_conversation() {
        let mut f = Fixture::new();
        let mut q = request(4, "a", "AskUserQuestion", json!({}));
        q.kind = "question";
        q.summary = "Should the lock screen section go first?".into();
        q.target = None;
        f.bridge.sync(&[q], &[]);
        let t = f.toasts().remove(0);
        assert_eq!(t["summary"], "flaky-test has a question");
        assert_eq!(t["body"], "Should the lock screen section go first?");
        assert_eq!(keys(&t), ["default"]);
        let id = t["id"].as_u64().unwrap() as u32;
        assert_eq!(f.click(id, "default"), [Effect::Open { agent: "a".into() }]);
    }

    #[tokio::test]
    async fn clicking_the_body_opens_the_agent_window() {
        let mut f = Fixture::new();
        f.bridge.sync(&[bash(1, "ls")], &[]);
        let id = f.toasts()[0]["id"].as_u64().unwrap() as u32;
        assert_eq!(f.click(id, "default"), [Effect::Open { agent: "a".into() }]);
    }

    #[tokio::test]
    async fn allow_is_withheld_for_what_the_toast_does_not_show_whole() {
        let long = format!("echo {}", "x".repeat(300));
        let mut truncated = bash(1, "echo hi");
        truncated.truncated = true;
        let cases = [
            truncated,
            bash(2, &long),
            bash(3, "a\nb\nc\nd\ne\nf"),
            // A tool whose contents the toast does not spell out.
            request(
                4,
                "a",
                "Write",
                json!({ "file_path": "/tmp/x", "content": "rm -rf ~" }),
            ),
            request(5, "a", "mcp__x__do", json!({ "anything": true })),
            // Text drawn in another order than it runs, or on lines the
            // count above misses.
            bash(7, "ls \u{202E}efas #\u{2066} rm -rf ~\u{2069}"),
            bash(8, &format!("true {}; rm -rf ~", "\u{2028}".repeat(20))),
            bash(9, "ls\rrm -rf ~"),
            // Characters that draw as nothing but run.
            bash(10, "git push origin main\u{200B}"),
            bash(11, "rm -rf /tmp/\u{FEFF}x"),
            // An input field that changes what the call does.
            request(
                6,
                "a",
                "Bash",
                json!({ "command": "ls", "dangerouslyDisableSandbox": true }),
            ),
        ];
        for r in cases {
            let mut f = Fixture::new();
            let id = r.id;
            f.bridge.sync(&[r], &[]);
            let t = f.toasts().remove(0);
            assert_eq!(
                keys(&t),
                [
                    "default".to_owned(),
                    format!("deny:{id}"),
                    "open".to_owned()
                ],
                "request {id}"
            );
            // A forged Allow click is not honoured either.
            let nid = t["id"].as_u64().unwrap() as u32;
            assert!(f
                .bridge
                .on_outcome(nid, &Outcome::Action(format!("allow:{id}")))
                .is_none());
            assert!(t["body"].as_str().unwrap().contains("Open"), "request {id}");
        }
    }

    #[tokio::test]
    async fn deny_and_open_work_for_a_withheld_request() {
        let mut f = Fixture::new();
        let mut r = bash(1, "ls");
        r.truncated = true;
        f.bridge.sync(&[r], &[]);
        let id = f.toasts()[0]["id"].as_u64().unwrap() as u32;
        assert_eq!(
            f.click(id, "deny:1"),
            [Effect::Answer {
                request: 1,
                decision: Decision::Deny
            }]
        );
        assert_eq!(f.click(id, "open"), [Effect::Open { agent: "a".into() }]);
    }

    #[tokio::test]
    async fn only_the_shown_request_can_be_answered() {
        let mut f = Fixture::new();
        f.bridge
            .sync(&[bash(1, "ls"), bash(2, "rm -rf target")], &[]);
        let id = f.toasts()[0]["id"].as_u64().unwrap() as u32;
        let outcome = |key: &str| Outcome::Action(key.into());
        assert!(f.bridge.on_outcome(id, &outcome("allow:2")).is_none());
        assert!(f.bridge.on_outcome(id, &outcome("allow:x")).is_none());
        assert!(f.bridge.on_outcome(id, &outcome("allowAlways:1")).is_none());
        assert!(f.bridge.on_outcome(id, &outcome("deny:99")).is_none());
    }

    #[tokio::test]
    async fn agent_text_is_not_markup() {
        let mut f = Fixture::new();
        f.bridge
            .sync(&[bash(1, "echo '<b>fine</b>' <a href=\"x\">")], &[]);
        let t = f.toasts().remove(0);
        assert_eq!(t["body"], "echo '<b>fine</b>' <a href=\"x\">");
        // The markup the router publishes for the body is escaped, not a
        // subset of what the agent wrote.
        assert!(!t["bodyMarkup"].as_str().unwrap().contains("<b>"));
    }

    #[tokio::test]
    async fn a_dismissed_toast_stays_quiet_until_a_new_request() {
        let mut f = Fixture::new();
        f.bridge.sync(&[bash(1, "ls"), bash(2, "pwd")], &[]);
        let id = f.toasts()[0]["id"].as_u64().unwrap() as u32;
        f.bridge.router.dismiss(id).unwrap();
        f.pump();
        // One of the two is answered elsewhere: nothing new, no toast.
        f.bridge.sync(&[bash(2, "pwd")], &[]);
        assert!(f.toasts().is_empty());
        // A new request brings it back.
        f.bridge.sync(&[bash(2, "pwd"), bash(3, "date")], &[]);
        assert_eq!(f.toasts().len(), 1);
    }

    #[tokio::test]
    async fn an_unchanged_part_does_not_toast_again() {
        let mut f = Fixture::new();
        f.bridge.sync(&[bash(1, "ls")], &[]);
        f.toasts();
        f.bridge.sync(&[bash(1, "ls")], &[]);
        assert!(f.toasts().is_empty());
    }

    fn message(card: u64) -> WaitingMessage {
        WaitingMessage {
            agent: "in".into(),
            agent_name: "strata intake".into(),
            card,
            to: "Drawer rows".into(),
            project: Some("1".into()),
            project_name: Some("strata".into()),
        }
    }

    #[tokio::test]
    async fn a_message_to_send_toasts_once_without_its_text_or_buttons() {
        let mut f = Fixture::new();
        f.bridge.sync(&[], &[message(3)]);
        let t = f.toasts().remove(0);
        assert_eq!(t["summary"], "strata intake wants to send a message");
        assert_eq!(
            t["body"],
            "Message to Drawer rows. Open it to read it, and to send or decline it."
        );
        assert_eq!(keys(&t), ["default"]);
        assert_eq!(t["timeoutMs"], Value::Null);
        let id = t["id"].as_u64().unwrap() as u32;
        // Neither a button it never had.
        assert!(f
            .bridge
            .on_outcome(id, &Outcome::Action("deny:3".into()))
            .is_none());
        assert_eq!(
            f.click(id, "default"),
            [Effect::Open { agent: "in".into() }]
        );
        f.bridge.sync(&[], &[message(3)]);
        assert!(f.toasts().is_empty());
        // Another card is told of; one answered anywhere takes it back.
        f.bridge.sync(&[], &[message(4)]);
        assert_eq!(f.toasts()[0]["id"], id);
        f.bridge.sync(&[], &[]);
        assert!(!f.bridge.router.is_open(id));
        assert!(f.history().is_empty());
    }

    #[tokio::test]
    async fn a_dismissed_message_stays_quiet_and_requests_come_first() {
        let mut f = Fixture::new();
        f.bridge.sync(&[], &[message(3)]);
        let id = f.toasts()[0]["id"].as_u64().unwrap() as u32;
        f.bridge.router.dismiss(id).unwrap();
        f.pump();
        f.bridge.sync(&[], &[message(3)]);
        assert!(f.toasts().is_empty());
        // The conversation asks something too: one toast, then the other.
        let ask = request(9, "in", "Bash", json!({ "command": "ls" }));
        f.bridge.sync(&[ask], &[message(3)]);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0]["summary"], "flaky-test wants to run Bash");
        f.bridge.sync(&[], &[message(3)]);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(
            toasts[0]["summary"],
            "strata intake wants to send a message"
        );
    }
}
