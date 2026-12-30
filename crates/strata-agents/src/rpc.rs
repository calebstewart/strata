//! The `agent.*` methods: what hooks call (`agent.event`), what clients
//! call (`agent.list`, `agent.forget`, `agent.spend`, `agent.window.open`,
//! and `agent.spawn`, `agent.prompt`, `agent.attachment.*`, `agent.interrupt`, `agent.stop`,
//! `agent.rename`, `agent.brief`, `agent.model`, `agent.mode`, `agent.discard`, `agent.worktrees`, `agent.diffStat`, `agent.handOff` and `agent.resumeAtReset` for hosted agents,
//! `agent.diff`, `agent.merge`, `agent.rebase`, `agent.pullRequest.draft`, `agent.pullRequest` and `agent.dismiss` for diff review,
//! `agent.request.*` and `agent.rule.*` for what they ask, `agent.commands`
//! for their slash commands, `agent.files` for their worktree's files;
//! `agent.closed.list` and `agent.reopen` are in
//! `reopen`), and what the
//! agent host calls (`agent.host.*`). Design mode's methods
//! (`agent.design.*`, `agent.host.design`, `design.*`) are in `design`.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::host::{HostedSession, PeerHost};
use super::model::Start;
use super::requests::{AnswerParams, HostRequest};
use super::{now_ms, AgentService};
use strata_base::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventParams {
    /// Which CLI sent it (`claude-code`).
    adapter: String,
    /// The CLI's raw event, unchanged.
    payload: Value,
    /// The agent's process, if the hook could find it.
    #[serde(default)]
    pid: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectParams {
    id: String,
    /// The `work` that was shown.
    #[serde(default)]
    expect: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PullRequestParams {
    id: String,
    #[serde(default)]
    draft: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowParams {
    /// Open on this agent's session, in its project.
    #[serde(default)]
    agent: Option<String>,
    /// Or open this project's window on whatever it last showed.
    #[serde(default)]
    project: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpendParams {
    /// The first day to count, YYYY-MM-DD (local time); default this
    /// week's Monday.
    #[serde(default)]
    since: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SpawnParams {
    /// The absolute directory the agent works in.
    cwd: String,
    #[serde(default)]
    prompt: Option<String>,
    /// The worktree's and branch's name; made from the prompt if absent.
    #[serde(default)]
    name: Option<String>,
    /// Its title from the start; asked for after the first reply if absent.
    #[serde(default)]
    title: Option<String>,
    /// The model and permission mode it starts with (`agents::model`);
    /// Claude Code's settings without them.
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
    /// Required for `bypassPermissions`.
    #[serde(default)]
    confirm: bool,
    /// Staged attachments' ids (`agent.attachment.*`), sent with the
    /// prompt.
    #[serde(default)]
    attachments: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteParams {
    id: String,
    /// The old form: `true` is `requests`, `false` is `off`.
    #[serde(default)]
    on: Option<bool>,
    #[serde(default)]
    level: Option<super::remote::Level>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteStatusParams {
    status: super::remote::Status,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    link: Option<String>,
    #[serde(default)]
    server: Option<super::remote::Server>,
    #[serde(default)]
    others: Vec<super::remote::Other>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteConfirmParams {
    server: String,
    members: Vec<String>,
}

/// A connection that reported the bridge's status, and its token
/// (`AgentService::remote_reporter`).
type Reporter = (std::sync::Weak<strata_base::rpc::peer::Peer>, u64);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteConfigureParams {
    #[serde(default)]
    token: Option<String>,
    settings: super::remote::Settings,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelParams {
    id: String,
    /// An alias or a full model id; `default` for Claude Code's default.
    model: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModeParams {
    id: String,
    mode: String,
    /// Required for `bypassPermissions`.
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PromptParams {
    id: String,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    attachments: Vec<String>,
    /// `phone`: typed on the phone (strata-remote).
    #[serde(default)]
    via: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachFileParams {
    /// The file's absolute path.
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FitParams {
    id: String,
    /// `scaled` or `path`.
    #[serde(rename = "as")]
    how: super::attachment::Fit,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResumeAtResetParams {
    id: String,
    /// Off: no longer resume it.
    #[serde(default = "yes")]
    on: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReleasePromptParams {
    id: String,
    uuid: String,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MovePromptParams {
    id: String,
    uuid: String,
    to: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelPromptParams {
    id: String,
    uuid: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeldParams {
    id: String,
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameParams {
    id: String,
    title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BriefParams {
    agent: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachParams {
    #[serde(default)]
    sessions: Vec<HostedSession>,
    /// The host's build (its store path), if it knows it (`upgrade`).
    #[serde(default)]
    build: Option<String>,
    /// What it can do beyond the base protocol: `attachments` (`content`
    /// on `agent.host.prompt` and `.spawn`).
    #[serde(default)]
    features: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageParams {
    session: String,
    message: Value,
    /// The host cut the message short.
    #[serde(default)]
    truncated: bool,
}

/// `agent.host.request`'s params: a [`HostRequest`] and its `session`.
/// (serde cannot flatten a struct that refuses unknown fields.)
fn request_params(params: Value) -> Result<(String, HostRequest), RpcError> {
    let Value::Object(mut map) = params else {
        return Err(RpcError::invalid_params("params must be an object"));
    };
    let session = match map.remove("session") {
        Some(Value::String(s)) => s,
        _ => return Err(RpcError::invalid_params("session must be a string")),
    };
    let request = serde_json::from_value(Value::Object(map))
        .map_err(|e| RpcError::invalid_params(e.to_string()))?;
    Ok((session, request))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WithdrawParams {
    session: String,
    tool_use_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleParams {
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClosedParams {
    session: String,
    #[serde(default)]
    error: Option<String>,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    let s = service.clone();
    // Events are applied in the order they are accepted: the state machine
    // depends on it, and blocking-pool tasks alone could overtake each other.
    // A tokio mutex queues its waiters first-come, first-served. The host's
    // reports take the same turn.
    let order = Arc::new(tokio::sync::Mutex::new(()));
    let o = order.clone();
    registry.register("agent.event", move |p: EventParams| {
        let s = s.clone();
        let order = o.clone();
        async move {
            if !p.payload.is_object() {
                return Err(RpcError::invalid_params("payload must be an object"));
            }
            // `ingest` looks up the process, walks the file system for the project and
            // writes sqlite, so it runs on the blocking pool, not on a
            // runtime thread (hooks can arrive in bursts).
            let _turn = order.lock().await;
            let now = now_ms();
            tokio::task::spawn_blocking(move || s.ingest(&p.adapter, &p.payload, p.pid, now))
                .await
                .map_err(|e| RpcError::internal(format!("agent.event failed: {e}")))?
        }
    });

    let s = service.clone();
    registry.register("agent.list", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<_, RpcError>(s.list()) }
    });

    let s = service.clone();
    registry.register("agent.forget", move |p: IdParams| {
        let s = s.clone();
        async move {
            // The session's work may have landed on origin: the checkout
            // catches up, in the background.
            let repo = s.repo_of(&p.id);
            let done = s.forget_agent(&p.id).await;
            if let (Ok(_), Some(repo)) = (&done, repo) {
                s.sync_checkout_later(repo);
            }
            done
        }
    });

    let s = service.clone();
    registry.register("agent.window.open", move |p: WindowParams| {
        let s = s.clone();
        async move { s.open_window(p.agent.as_deref(), p.project) }
    });

    let s = service.clone();
    registry.register("agent.spend", move |p: SpendParams| {
        let s = s.clone();
        async move {
            tokio::task::spawn_blocking(move || s.spend_summary(p.since.as_deref()))
                .await
                .map_err(|e| RpcError::internal(format!("agent.spend failed: {e}")))?
        }
    });

    // Hosted agents.
    let s = service.clone();
    registry.register("agent.spawn", move |p: SpawnParams| {
        let s = s.clone();
        async move {
            let start = Start::new(p.model.as_deref(), p.permission_mode.as_deref(), p.confirm)?;
            s.spawn_with(p.cwd, p.prompt, p.name, p.title, start, &p.attachments)
                .await
        }
    });
    let s = service.clone();
    registry.register("agent.model", move |p: ModelParams| {
        let s = s.clone();
        async move { s.set_model(&p.id, &p.model).await }
    });
    let s = service.clone();
    registry.register("agent.remote", move |p: RemoteParams| {
        let s = s.clone();
        async move {
            use super::remote::Level;
            let level = match (p.level, p.on) {
                (Some(level), _) => level,
                (None, Some(true)) => Level::Requests,
                (None, Some(false)) => Level::Off,
                (None, None) => return Err(RpcError::invalid_params("give a level")),
            };
            s.set_remote(&p.id, level)
        }
    });
    let s = service.clone();
    // The connection that reports is the bridge's: when it closes, the
    // bridge is gone and the status turns off.
    let reporters: Arc<std::sync::Mutex<Vec<Reporter>>> = Arc::default();
    registry.register_peer(
        "agent.remote.status",
        move |p: RemoteStatusParams, peer: Arc<strata_base::rpc::peer::Peer>| {
            let s = s.clone();
            let reporters = reporters.clone();
            async move {
                let known = {
                    let mut list = reporters.lock().unwrap();
                    list.retain(|(w, _)| w.strong_count() > 0);
                    list.iter()
                        .find(|(w, _)| w.upgrade().is_some_and(|p| Arc::ptr_eq(&p, &peer)))
                        .map(|(_, token)| *token)
                };
                let found = super::remote::Found {
                    server: p.server,
                    others: p.others,
                };
                s.remote_status_found(p.status, p.detail.as_deref(), p.link.as_deref(), found)?;
                if known.is_none() {
                    let token = s.remote_reporter();
                    reporters
                        .lock()
                        .unwrap()
                        .push((Arc::downgrade(&peer), token));
                    let watch = s.clone();
                    tokio::spawn(async move {
                        peer.closed().await;
                        watch.remote_bridge_gone(token);
                    });
                }
                Ok::<_, RpcError>(serde_json::json!({}))
            }
        },
    );
    let s = service.clone();
    registry.register("agent.remote.configure", move |p: RemoteConfigureParams| {
        let s = s.clone();
        async move {
            s.configure_remote(p.token.as_deref(), p.settings)
                .await
                .map(|()| serde_json::json!({}))
        }
    });
    let s = service.clone();
    registry.register("agent.remote.confirm", move |p: RemoteConfirmParams| {
        let s = s.clone();
        async move {
            s.confirm_remote(&p.server, &p.members)
                .map(|()| serde_json::json!({}))
        }
    });
    let s = service.clone();
    registry.register("agent.remote.forget", move |_: NoParams| {
        let s = s.clone();
        async move { s.forget_remote().await.map(|()| serde_json::json!({})) }
    });
    let s = service.clone();
    registry.register("agent.mode", move |p: ModeParams| {
        let s = s.clone();
        async move { s.set_mode(&p.id, &p.mode, p.confirm).await }
    });
    let s = service.clone();
    registry.register("agent.prompt", move |p: PromptParams| {
        let s = s.clone();
        async move {
            let phone = match p.via.as_deref() {
                None => false,
                Some("phone") => true,
                Some(other) => {
                    return Err(RpcError::invalid_params(format!("unknown via {other:?}")))
                }
            };
            let uuid = s
                .prompt_from(&p.id, p.prompt, &p.attachments, phone)
                .await?;
            Ok::<_, RpcError>(json!({ "uuid": uuid }))
        }
    });
    // Attachments (`agents::attachment`): files read in a blocking task.
    let s = service.clone();
    registry.register("agent.attachment.paste", move |_: NoParams| {
        let s = s.clone();
        async move {
            let pasted = tokio::task::spawn_blocking(move || s.attachments()?.paste())
                .await
                .map_err(|e| RpcError::internal(format!("agent.attachment.paste failed: {e}")))??;
            Ok::<_, RpcError>(json!({ "attachment": pasted }))
        }
    });
    let s = service.clone();
    registry.register("agent.attachment.add", move |p: AttachFileParams| {
        let s = s.clone();
        async move {
            let added = tokio::task::spawn_blocking(move || s.attachments()?.add(&p.path))
                .await
                .map_err(|e| RpcError::internal(format!("agent.attachment.add failed: {e}")))??;
            Ok::<_, RpcError>(json!({ "attachment": added }))
        }
    });
    let s = service.clone();
    registry.register("agent.attachment.fit", move |p: FitParams| {
        let s = s.clone();
        async move {
            let fitted = tokio::task::spawn_blocking(move || s.attachments()?.fit(&p.id, p.how))
                .await
                .map_err(|e| RpcError::internal(format!("agent.attachment.fit failed: {e}")))??;
            Ok::<_, RpcError>(json!({ "attachment": fitted }))
        }
    });
    let s = service.clone();
    registry.register("agent.attachment.remove", move |p: IdParams| {
        let s = s.clone();
        async move {
            s.attachments()?.remove(&p.id)?;
            Ok::<_, RpcError>(json!({}))
        }
    });
    let s = service.clone();
    registry.register("agent.resumeAtReset", move |p: ResumeAtResetParams| {
        let s = s.clone();
        async move {
            let at = s.resume_at_reset(&p.id, p.on, now_ms())?;
            Ok::<_, RpcError>(json!({ "resumeAt": at }))
        }
    });
    let s = service.clone();
    registry.register("agent.prompt.cancel", move |p: CancelPromptParams| {
        let s = s.clone();
        async move {
            let cancelled = s.cancel_prompt(&p.id, &p.uuid).await?;
            Ok::<_, RpcError>(json!({ "cancelled": cancelled }))
        }
    });
    let s = service.clone();
    registry.register("agent.prompt.hold", move |p: CancelPromptParams| {
        let s = s.clone();
        async move { s.hold_prompt(&p.id, &p.uuid).await }
    });
    let s = service.clone();
    registry.register("agent.prompt.release", move |p: ReleasePromptParams| {
        let s = s.clone();
        async move {
            s.release_prompt(&p.id, &p.uuid, p.text).await?;
            Ok::<_, RpcError>(json!({}))
        }
    });
    let s = service.clone();
    registry.register("agent.prompt.move", move |p: MovePromptParams| {
        let s = s.clone();
        async move { s.move_prompt(&p.id, &p.uuid, p.to).await }
    });
    let s = service.clone();
    registry.register("agent.held.deliver", move |p: HeldParams| {
        let s = s.clone();
        async move {
            let outcome = s.deliver_held(&p.id, &p.key).await?;
            Ok::<_, RpcError>(json!({ "outcome": outcome }))
        }
    });
    let s = service.clone();
    registry.register_peer("agent.prompt.unsent", move |p: IdParams, peer| {
        let s = s.clone();
        async move {
            // They are handed over once: not to a client that has gone.
            if peer.is_closed() {
                return Err(RpcError::internal("the client's connection is closed"));
            }
            s.take_unsent(&p.id)
        }
    });
    let s = service.clone();
    registry.register("agent.interrupt", move |p: IdParams| {
        let s = s.clone();
        async move { s.interrupt(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.stop", move |p: IdParams| {
        let s = s.clone();
        async move { s.stop(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.rename", move |p: RenameParams| {
        let s = s.clone();
        async move { s.rename(&p.id, &p.title).await }
    });
    let s = service.clone();
    registry.register("agent.brief", move |p: BriefParams| {
        let s = s.clone();
        async move { s.brief(&p.agent) }
    });
    let s = service.clone();
    registry.register("agent.discard", move |p: ExpectParams| {
        let s = s.clone();
        async move {
            // The session's work may have landed on origin: the checkout
            // catches up, in the background.
            let repo = s.repo_of(&p.id);
            let done = s.discard(&p.id, p.expect).await;
            if let (Ok(_), Some(repo)) = (&done, repo) {
                s.sync_checkout_later(repo);
            }
            done
        }
    });
    let s = service.clone();
    registry.register("agent.handOff", move |p: IdParams| {
        let s = s.clone();
        async move { s.hand_off(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.diffStat", move |p: IdParams| {
        let s = s.clone();
        async move {
            let (stat, work) = s.diff_stat_and_work(&p.id).await?;
            let ready = match s.repo_of(&p.id) {
                Some(repo) => s.pull_request_ready(&repo).await,
                None => false,
            };
            let mut reply = serde_json::to_value(stat)
                .map_err(|e| RpcError::internal(format!("agent.diffStat failed: {e}")))?;
            reply["canPullRequest"] = json!(ready);
            reply["work"] = json!(work);
            Ok::<_, RpcError>(reply)
        }
    });
    let s = service.clone();
    registry.register("agent.diff", move |p: IdParams| {
        let s = s.clone();
        async move { s.diff(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.merge", move |p: ExpectParams| {
        let s = s.clone();
        async move {
            // The session's work may have landed on origin: the checkout
            // catches up, in the background.
            let repo = s.repo_of(&p.id);
            let done = s.merge(&p.id, p.expect).await;
            if let (Ok(_), Some(repo)) = (&done, repo) {
                s.sync_checkout_later(repo);
            }
            done
        }
    });
    let s = service.clone();
    registry.register("agent.rebase", move |p: IdParams| {
        let s = s.clone();
        async move { s.rebase(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.pullRequest.draft", move |p: IdParams| {
        let s = s.clone();
        async move { s.pull_request_draft(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.pullRequest", move |p: PullRequestParams| {
        let s = s.clone();
        async move { s.pull_request(&p.id, p.draft).await }
    });
    let s = service.clone();
    registry.register("agent.dismiss", move |p: IdParams| {
        let s = s.clone();
        async move { s.dismiss(&p.id) }
    });
    let s = service.clone();
    registry.register("agent.worktrees", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<_, RpcError>(s.worktrees()) }
    });

    // The agent host. Attaching makes the calling connection the host:
    // strata-core sends it `agent.host.*` requests until it closes.
    let s = service.clone();
    registry.register_peer("agent.host.attach", move |p: AttachParams, peer| {
        let s = s.clone();
        async move {
            if peer.is_closed() {
                return Err(RpcError::invalid_params(
                    "agent.host.attach needs a connection to call back",
                ));
            }
            let (generation, orphans, deliveries) = s.host_attach(
                Arc::new(PeerHost(peer.clone())),
                p.sessions,
                p.build,
                now_ms(),
            )?;
            s.set_host_features(generation, p.features);
            let watch = s.clone();
            tokio::spawn(async move {
                peer.closed().await;
                watch.host_detach(generation, now_ms());
            });
            if !orphans.is_empty() {
                let s = s.clone();
                tokio::spawn(async move { s.stop_orphans(orphans).await });
            }
            if !deliveries.is_empty() {
                let s = s.clone();
                tokio::spawn(async move { s.deliver(deliveries).await });
            }
            Ok::<_, RpcError>(json!({}))
        }
    });

    let s = service.clone();
    let o = order.clone();
    registry.register("agent.host.message", move |p: MessageParams| {
        let s = s.clone();
        let order = o.clone();
        async move {
            let _turn = order.lock().await;
            let now = now_ms();
            // The end of a turn may title the session (`title`).
            let result = (p.message.get("type").and_then(Value::as_str) == Some("result"))
                .then(|| (p.session.clone(), p.message.clone()));
            let t = s.clone();
            let reply = tokio::task::spawn_blocking(move || {
                t.host_message_cut(&p.session, &p.message, p.truncated, now)
            })
            .await
            .map_err(|e| RpcError::internal(format!("agent.host.message failed: {e}")))??;
            if let Some((session, message)) = result {
                s.after_host_message(&session, &message);
                // And may park its intake conversation (`idea`).
                s.after_intake_turn(&session);
                // Its conversation is read on, for search (`conversations`).
                s.after_turn(&session);
            }
            Ok(reply)
        }
    });

    let s = service.clone();
    let o = order.clone();
    registry.register("agent.host.closed", move |p: ClosedParams| {
        let s = s.clone();
        let order = o.clone();
        async move {
            let _turn = order.lock().await;
            s.host_closed(&p.session, p.error, now_ms())
        }
    });

    // What hosted sessions ask the user. Requests take the same turn as
    // messages: a request follows the tool call it is about.
    let s = service.clone();
    let o = order.clone();
    registry.register("agent.host.request", move |p: Value| {
        let s = s.clone();
        let order = o.clone();
        async move {
            let (session, request) = request_params(p)?;
            let _turn = order.lock().await;
            let now = now_ms();
            let plan = request.tool == super::requests::PLAN_TOOL;
            let service = s.clone();
            let result =
                tokio::task::spawn_blocking(move || service.host_request(&session, &request, now))
                    .await
                    .map_err(|e| RpcError::internal(format!("agent.host.request failed: {e}")))??;
            // A plan is shown as a design (#378), beside the answer: the
            // host is not kept waiting on the page.
            if let (true, Some(id), None) = (plan, result.id, &result.answer) {
                tokio::spawn(async move { s.show_plan(id).await });
            }
            Ok(result)
        }
    });
    let s = service.clone();
    registry.register("agent.host.withdraw", move |p: WithdrawParams| {
        let s = s.clone();
        let order = order.clone();
        async move {
            let _turn = order.lock().await;
            s.host_withdraw(&p.session, &p.tool_use_id, now_ms())
        }
    });

    let s = service.clone();
    registry.register("agent.request.list", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<_, RpcError>(s.list_requests()) }
    });
    let s = service.clone();
    registry.register("agent.request.answer", move |p: AnswerParams| {
        let s = s.clone();
        async move { s.answer_request(p).await }
    });
    let s = service.clone();
    registry.register("agent.rule.list", move |_: NoParams| {
        let s = s.clone();
        async move { s.list_rules() }
    });
    super::design::register(registry, service.clone());
    super::approve::register(registry, service.clone());
    super::review_notes::register(registry, service.clone());
    super::intake::register(registry, service.clone());
    super::session_proposal::register(registry, service.clone());
    super::intake_github::register(registry, service.clone());
    super::intake_message::register(registry, service.clone());
    super::issues::register(registry, service.clone());
    super::pulls::register(registry, service.clone());
    super::idea::register(registry, service.clone());
    super::reopen::register(registry, service.clone());
    super::conversations::register(registry, service.clone());
    super::messages::register(registry, service.clone());
    super::commands::register(registry, service.clone());
    super::files::register(registry, service.clone());

    let s = service;
    registry.register("agent.rule.revoke", move |p: RuleParams| {
        let s = s.clone();
        async move { s.revoke_rule(p.id).map(|()| Value::Null) }
    });
}
