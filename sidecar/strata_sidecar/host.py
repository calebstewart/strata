"""The hosted sessions, and the `agent.host.*` methods strata-core calls.

strata-core decides everything (which sessions exist, what they are asked);
the host runs them and reports back what each one says. It keeps just
enough to tell strata-core where things stand when it (re)attaches: which
sessions are open, whether a turn is running, and the last turn's result.
That is how a restart of strata-core loses nothing: the next attach brings
it up to date.

Each attach also says which build this host is (`build`, the package's
store path), so strata-core can tell that a home-manager switch left it on an
older one and restart it once no agent is busy. So that it can tell when
none is, each session also lists the background tasks and sub-agents still
running in it (`tasks`, followed from its task messages), which can outlive
a turn.

A session starts with the model and permission mode strata-core gives it
(`agent.host.spawn`), and strata-core switches them while it runs
(`agent.host.model`, `agent.host.mode`). What a session runs with, it says
itself, in its messages (`init`, `status`): the host keeps nothing of it.

Each session's slash commands (`commands`) are reported when they change
(`agent.host.commands`): once it is open, and when an init message changes
them. Each attach carries them too.

When a session wants a tool its settings do not allow, or asks the user a
question, the SDK's permission callback (`Host._ask`) reports it to
strata-core (`agent.host.request`) and waits until strata-core sends the
answer (`agent.host.answer`). The requests a session waits on are part of
what each attach reports, so they survive strata-core restarting. Nothing is
allowed unless strata-core says so: a request it refuses is denied.

A prompt strata-core sends gives a `uuid` (`agent.host.prompt`,
`agent.host.spawn`). Claude Code queues one that arrives mid-turn and takes
it later, into the running turn or as the next one; it reports what becomes
of it (`command_lifecycle` messages, forwarded like any other). The host
keeps the prompts not done yet (`queued`, `track_queued`), so each attach
carries them, and withdraws one not taken yet when strata-core asks
(`agent.host.cancel`).

Claude Code cannot change a queued prompt's text, nor take one back under
the uuid it was withdrawn with (#388). So to edit one, strata-core holds it
(`agent.host.hold`): it and every prompt after it are withdrawn, newest
first, and kept here, `held`, in their place; a prompt sent meanwhile is
held behind them. `agent.host.release` sends them all again, in order, each
under a new uuid, one perhaps with new text. A session that ends with
prompts held leaves them unsent, as any it never took. A prompt is moved
in the queue the same way (`agent.host.move`, #389): the ones from its
old or new place on, whichever is earlier, are withdrawn and sent again in
the new order.

A message from another session that a session holds back from Claude
(Claude Code's `peer_message_hold` messages, forwarded like any other) is
delivered when strata-core asks, for the person who pressed Deliver
(`agent.host.deliver`).

A session's agent opens and closes its design (design mode) with the
`strata` MCP server's tools (`design`), which call strata-core through the
host (`agent.host.design`, `Host._design`). A hand-off leaves the tools
behind with the session; strata-core closes the design itself.

A spawn with `intake` starts a project's intake conversation (`intake`):
read-only tools, no design tools, and the snapshot strata-core built for it
in its system prompt. Its orchestrator's tools call strata-core the same
way (`agent.host.intake`, `Host._intake`).
"""

from __future__ import annotations

import asyncio
import contextlib
import logging
import re
import time
import uuid as uuids
from dataclasses import dataclass, field
from functools import partial
from typing import Any

from . import attachments
from .backend import BYPASS, GITHUB_ACTIONS, MODES, WAITING_ACTIONS, Backend, Session
from .commands import merge
from .core import INTERNAL_ERROR, INVALID_PARAMS, NOT_FOUND, Connection, ConnectionClosed, RpcError
from .wire import fit

log = logging.getLogger(__name__)

# What this host tells strata-core it can do (`agent.host.attach`):
# `attachments`, `content` blocks on `agent.host.prompt` and `.spawn`.
# `hold`, `agent.host.hold` and `agent.host.release`. `move`,
# `agent.host.move`.
FEATURES = ("attachments", "hold", "move")


@dataclass
class Hosted:
    session: str
    cwd: str
    handle: Session
    # A turn is running: a prompt was sent and its result has not come.
    busy: bool = False
    last_result: dict[str, Any] | None = None
    # strata-core asked for it to close, so its end is no news.
    closing: bool = False
    # It has a transcript: resumed, or a turn has ended since it started.
    # Before that a rename has nothing to be recorded in.
    persisted: bool = False
    pump: asyncio.Task[None] | None = field(default=None, repr=False)
    # What it waits on, by tool call id.
    requests: dict[str, Waiting] = field(default_factory=dict, repr=False)
    # Its slash commands (`commands.merge`), and the last init message's
    # data they were merged from.
    commands: list[dict[str, Any]] = field(default_factory=list, repr=False)
    init: dict[str, Any] | None = field(default=None, repr=False)
    # Its background tasks and sub-agents still running (`track_task`), by
    # id: they can outlive a turn, and only the host can tell strata-core
    # about them after it restarts.
    tasks: dict[str, dict[str, Any]] = field(default_factory=dict, repr=False)
    # Prompts sent with a uuid and not done yet (`track_queued`), by uuid,
    # oldest first: `{"uuid", "prompt", "sentAt", "taken", "truncated",
    # "attachments", "held"?}`.
    queued: dict[str, dict[str, Any]] = field(default_factory=dict, repr=False)
    # What each prompt in `queued` was sent as, to send it again once held
    # (`Sent`), by uuid. Not reported.
    sends: dict[str, Sent] = field(default_factory=dict, repr=False)
    # Holds and releases one at a time.
    holding: asyncio.Lock = field(default_factory=asyncio.Lock, repr=False)


# A session-reference block strata-core adds after a prompt's text
# (crates/strata-core/src/agents/session_refs.rs): its opening line (every
# value quoted, so no line break), its sentence (one line) and its closing
# tag, each on a line of its own.
SESSION_REF = re.compile(r"(?m)^<strata-session-ref [^\n]*>\n[^\n]*\n</strata-session-ref>$\n*")


@dataclass
class Sent:
    """A queued prompt as it went to Claude Code: the whole prompt, the
    user's own text in it (`_text`), and its content blocks (None for text
    alone)."""

    prompt: str
    text: str
    content: list[dict[str, Any]] | None = None

    def edited(self, text: str, refs: str | None = None) -> Sent:
        """This prompt with the user's text replaced by `text`: what
        strata-core added after it (notes, a snapshot) and the attachments
        stay. With `refs`, its session-reference blocks are replaced by
        those (strata-core's, for the new text; empty for none). RpcError
        when nothing would be left to send."""
        old = self.text.rstrip()
        if old and not self.prompt.startswith(old):
            raise RpcError(INVALID_PARAMS, "this prompt's text cannot be told from what was added to it")
        rest = self.prompt[len(old) :].strip()
        if refs is not None:
            kept = SESSION_REF.sub("", rest).strip()
            rest = "\n\n".join(p for p in (kept, refs.strip()) if p)
        new = text.rstrip()
        prompt = (new + "\n\n" + rest if new else rest) if rest else text
        content = None
        if self.content is not None:
            blocks = self.content
            if self.prompt.strip() and blocks and blocks[0] == {"type": "text", "text": self.prompt}:
                blocks = blocks[1:]
            content = ([{"type": "text", "text": prompt}] if prompt.strip() else []) + blocks
        if not prompt.strip() and not content:
            raise RpcError(INVALID_PARAMS, "an empty reply cannot be sent: withdraw it instead")
        return Sent(prompt, text, content)


class _ResendFailed(Exception):
    """A held prompt could not be sent again: the renames done before it."""

    def __init__(self, renamed: list[dict[str, str]], message: str):
        super().__init__(message)
        self.renamed = renamed
        self.message = message


@dataclass
class Waiting:
    """One request a session waits on: what strata-core was told, and the
    answer to come."""

    request: dict[str, Any]
    answer: asyncio.Future[dict[str, Any]]


# Tasks kept per session, and the longest label kept, as strata-core keeps
# them (agents/live.rs).
MAX_TASKS = 32
MAX_LABEL = 160
# What a `task_updated` status says when the task is over.
_TASK_ENDED = frozenset({"completed", "failed", "stopped", "killed"})


def _task_field(message: dict[str, Any], name: str) -> Any:
    """A field of a task message: at its top level, else in its raw `data`."""
    value = message.get(name)
    data = message.get("data")
    if value is None and isinstance(data, dict):
        value = data.get(name)
    return value


def track_task(tasks: dict[str, dict[str, Any]], message: dict[str, Any], now_ms: int) -> None:
    """Follows the task messages (`task_started`, `task_progress`,
    `task_notification`, `task_updated`) into `tasks`, the ones still
    running, as `agent.host.attach` reports them."""
    if message.get("type") != "system":
        return
    subtype = message.get("subtype")
    task_id = _task_field(message, "task_id")
    if not isinstance(subtype, str) or not isinstance(task_id, str) or not task_id:
        return
    if subtype == "task_started" or (subtype == "task_progress" and task_id not in tasks):
        task: dict[str, Any] = {"taskId": task_id, "startedAt": now_ms}
        for key, name in (
            ("taskType", "task_type"),
            ("subagentType", "subagent_type"),
            ("description", "description"),
        ):
            value = _task_field(message, name)
            if isinstance(value, str) and value:
                task[key] = value[:MAX_LABEL]
        tasks.pop(task_id, None)
        tasks[task_id] = task
        while len(tasks) > MAX_TASKS:
            del tasks[next(iter(tasks))]
    elif subtype == "task_notification":
        tasks.pop(task_id, None)
    elif subtype == "task_updated":
        status = message.get("status")
        patch = _task_field(message, "patch")
        if status is None and isinstance(patch, dict):
            status = patch.get("status")
        if status in _TASK_ENDED:
            tasks.pop(task_id, None)


# Prompts kept per session, and how much of each is kept to show (strata-core
# shows the start of it).
MAX_QUEUED = 32
MAX_QUEUED_TEXT = 4096


def queue_prompt(
    queued: dict[str, dict[str, Any]],
    uuid: str,
    prompt: str,
    now_ms: int,
    attached: list[dict[str, Any]] | None = None,
) -> None:
    """Notes a prompt sent with `uuid`, until `track_queued` sees it done.
    `prompt` is what strata-core gives back if it is never sent: the user's
    text (`_text`); `attached`, what strata-core said was attached to it
    (`attachments.sent`)."""
    queued.pop(uuid, None)
    queued[uuid] = {
        "uuid": uuid,
        "prompt": prompt[:MAX_QUEUED_TEXT],
        "sentAt": now_ms,
        "taken": False,
        "truncated": len(prompt) > MAX_QUEUED_TEXT,
    }
    if attached:
        queued[uuid]["attachments"] = attached
    while len(queued) > MAX_QUEUED:
        del queued[next(iter(queued))]


def track_queued(queued: dict[str, dict[str, Any]], message: dict[str, Any]) -> None:
    """Follows `command_lifecycle` messages into `queued`: a prompt that
    `started` is taken (in the running turn or as a turn of its own), one
    `completed` or `cancelled` is done, and one `queued` again (an interrupt
    put it back) waits again."""
    if message.get("type") != "command_lifecycle":
        return
    entry = queued.get(message.get("command_uuid") or "")
    if entry is None:
        return
    state = message.get("state")
    if state == "started":
        entry["taken"] = True
    elif state == "queued":
        entry["taken"] = False
    elif state == "cancelled" and entry.get("held"):
        # Withdrawn to be held (`agent.host.hold`): it waits here.
        pass
    elif state in ("completed", "cancelled"):
        del queued[entry["uuid"]]


def _held(hosted: Hosted) -> list[str]:
    """The prompts held, oldest first."""
    return [e["uuid"] for e in hosted.queued.values() if e.get("held")]


def _renamed(
    queued: dict[str, dict[str, Any]], old: str, new: str, entry: dict[str, Any]
) -> dict[str, dict[str, Any]]:
    """`queued` with the prompt `old` replaced by `entry` under `new`, in
    the same place."""
    return {(new if k == old else k): (entry if k == old else v) for k, v in queued.items()}


def _reordered(queued: dict[str, dict[str, Any]], order: list[str]) -> dict[str, dict[str, Any]]:
    """`queued` with the prompts in `order` (those not taken) in that
    order, in the places they had between them; the others stay put."""
    moved = set(order)
    rest = iter(order)
    keys = [next(rest) if k in moved else k for k in queued]
    return {k: queued[k] for k in keys}


def _text(params: dict[str, Any], prompt: str | None) -> str:
    """What to keep of a prompt to give back: strata-core's `text` (the
    user's own, without the design notes or snapshot it added; empty for
    notes alone), else the prompt."""
    text = params.get("text")
    return text if isinstance(text, str) else prompt or ""


def _prompt(params: dict[str, Any], optional: bool = False) -> str | None:
    """`params["prompt"]`: non-empty, unless `content` carries the prompt
    (attachments alone have no text)."""
    if params.get("content") is not None and params.get("prompt") == "":
        return ""
    return _str(params, "prompt", optional=optional)


def _str(params: dict[str, Any], name: str, optional: bool = False) -> str | None:
    value = params.get(name)
    if value is None and optional:
        return None
    if not isinstance(value, str) or not value:
        raise RpcError(INVALID_PARAMS, f"{name} must be a non-empty string")
    return value


def _mode(params: dict[str, Any], name: str, optional: bool = False) -> str | None:
    """The permission mode `params[name]`: one of `MODES`."""
    value = params.get(name)
    if value is None and optional:
        return None
    if value not in MODES:
        raise RpcError(INVALID_PARAMS, f"{name} must be one of {', '.join(MODES)}")
    return value


def _intake(params: dict[str, Any]) -> str | None:
    """The snapshot of `params["intake"]` (`{"snapshot": string}`), for an
    intake session; `None` for any other."""
    value = params.get("intake")
    if value is None:
        return None
    snapshot = value.get("snapshot") if isinstance(value, dict) else None
    if not isinstance(snapshot, str):
        raise RpcError(INVALID_PARAMS, "intake must be {\"snapshot\": string}")
    return snapshot


class Host:
    def __init__(self, backend: Backend, build: str | None = None, staging: str | None = None):
        self._backend = backend
        # Where strata-core stages attachments (`attachments`).
        self._staging = staging if staging is not None else attachments.staging_dir()
        # What `agent.host.attach` reports as this host's build.
        self._build = build
        self.sessions: dict[str, Hosted] = {}
        self._core: Connection | None = None
        # Reports go out one at a time, each answered before the next, so
        # strata-core applies them in the order they happened.
        self._report_lock = asyncio.Lock()
        # Opening a session takes a while; two spawns of one session must
        # not both open it.
        self._opening: dict[str, asyncio.Lock] = {}
        # Withdrawals in flight, so they are not collected half-way.
        self._tasks: set[asyncio.Task[None]] = set()

    @property
    def handlers(self):
        return {
            "agent.host.spawn": self.spawn,
            "agent.host.prompt": self.prompt,
            "agent.host.interrupt": self.interrupt,
            "agent.host.cancel": self.cancel,
            "agent.host.hold": self.hold,
            "agent.host.release": self.release,
            "agent.host.move": self.move,
            "agent.host.deliver": self.deliver,
            "agent.host.stop": self.stop,
            "agent.host.answer": self.answer,
            "agent.host.title": self.title,
            "agent.host.pullRequestText": self.pull_request_text,
            "agent.host.rename": self.rename,
            "agent.host.model": self.set_model,
            "agent.host.mode": self.set_mode,
        }

    # ---- strata-core's connection ----

    async def attach(self, core: Connection) -> None:
        """Makes `core` the connection reports go to, and tells strata-core
        which sessions are open."""
        # Under the report lock: nothing that happens between the snapshot
        # and the attachment can be lost.
        async with self._report_lock:
            sessions = [
                {
                    "session": h.session,
                    "busy": h.busy,
                    "lastResult": h.last_result,
                    "requests": [w.request for w in h.requests.values()],
                    "commands": h.commands,
                    "tasks": list(h.tasks.values()),
                    "queued": list(h.queued.values()),
                }
                for h in self.sessions.values()
            ]
            # `features`: what this host can do that an older one cannot, so
            # strata-core never sends it what it would drop.
            params: dict[str, Any] = {"sessions": sessions, "features": list(FEATURES)}
            if self._build is not None:
                params["build"] = self._build
            try:
                await core.call("agent.host.attach", params)
            except RpcError as err:
                # A strata-core older than the build handshake (a rollback)
                # refuses the new fields; it has nothing to do with them.
                if err.code != INVALID_PARAMS or not any(
                    name in err.message for name in ("build", "tasks", "queued", "features")
                ):
                    raise
                params.pop("build", None)
                params.pop("features", None)
                for s in sessions:
                    del s["tasks"]
                    del s["queued"]
                await core.call("agent.host.attach", params)
            self._core = core

    def detach(self) -> None:
        self._core = None

    async def _report(self, method: str, params: dict[str, Any]) -> None:
        """Tells strata-core something. While it is away the report is
        dropped: the next attach carries what still matters."""
        async with self._report_lock:
            core = self._core
            if core is None or core.closed:
                return
            try:
                await core.call(method, params)
            except ConnectionClosed:
                pass
            except RpcError as err:
                log.warning("strata-core refused %s: %s", method, err.message)
            except Exception:
                # A report that cannot be sent must not end the session.
                log.exception("cannot send %s", method)

    # ---- What strata-core calls ----

    async def spawn(self, params: dict[str, Any]) -> dict[str, Any]:
        session = _str(params, "session")
        cwd = _str(params, "cwd")
        prompt = _prompt(params, optional=True)
        uuid = _str(params, "uuid", optional=True)
        resume = bool(params.get("resume", False))
        # Read before the session opens: an attachment that cannot be sent
        # starts nothing.
        content = await asyncio.to_thread(attachments.content, params, self._staging, prompt)
        model = _str(params, "model", optional=True)
        mode = _mode(params, "permissionMode", optional=True)
        # Where plan mode leads once its plan is approved; never bypass.
        plan_exit = _mode(params, "planExitMode", optional=True)
        if plan_exit == BYPASS:
            raise RpcError(INVALID_PARAMS, "planExitMode cannot be bypassPermissions")
        snapshot = _intake(params)
        assert session is not None and cwd is not None
        lock = self._opening.setdefault(session, asyncio.Lock())
        async with lock:
            hosted = self.sessions.get(session)
            if hosted is None:
                log.info("%s session %s in %s", "resuming" if resume else "starting", session, cwd)
                if mode == BYPASS:
                    log.warning("session %s starts in bypass: every tool runs unasked", session)
                try:
                    handle = await self._backend.open(
                        session,
                        cwd,
                        resume,
                        partial(self._ask, session),
                        model=model,
                        mode=mode,
                        # An intake session has no worktree to show designs
                        # from.
                        design_tool=None if snapshot is not None else partial(self._design, session),
                        intake_snapshot=snapshot,
                        intake_tool=None if snapshot is None else partial(self._intake, session),
                        plan_exit=plan_exit,
                        # A regular session can propose sessions (`proposals`).
                        session_tool=None if snapshot is not None else partial(self._session_tool, session),
                    )
                except Exception as err:
                    log.warning("cannot start session %s: %s", session, err)
                    raise RpcError(INTERNAL_ERROR, f"cannot start Claude Code: {err}") from err
                hosted = Hosted(session=session, cwd=cwd, handle=handle, persisted=resume)
                self.sessions[session] = hosted
                hosted.pump = asyncio.create_task(self._pump(hosted))
        if prompt is not None:
            return await self._send(
                hosted, prompt, uuid, _text(params, prompt), content, attachments.sent(params)
            )
        return {}

    async def prompt(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "prompt", "uuid"?, "text"?, "content"?,
        "attachments"?}`: sends a prompt; Claude Code queues it while a turn
        runs. With `uuid` (strata-core's), it is kept in `queued` until
        Claude Code reports it done, as `text` with its `attachments`. With
        `content` (attachments), those blocks are sent rather than
        `prompt`. Returns `{"held": true}` when it was held behind prompts
        held (`hold`) rather than sent."""
        hosted = self._get(_str(params, "session"))
        prompt = _prompt(params)
        uuid = _str(params, "uuid", optional=True)
        assert prompt is not None
        content = await asyncio.to_thread(attachments.content, params, self._staging, prompt)
        return await self._send(
            hosted, prompt, uuid, _text(params, prompt), content, attachments.sent(params)
        )

    async def cancel(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "uuid"}`: withdraws a queued prompt. Returns
        `{"cancelled": bool}`: false when Claude Code had already taken it
        (or never had it). A held one (`hold`) is dropped here. -32001 if the
        session is not open."""
        hosted = self._get(_str(params, "session"))
        uuid = _str(params, "uuid")
        assert uuid is not None
        entry = hosted.queued.get(uuid)
        if entry is not None and entry.get("held"):
            # Held, it is out of Claude Code's queue already: only here.
            hosted.queued.pop(uuid, None)
            hosted.sends.pop(uuid, None)
            return {"cancelled": True}
        try:
            cancelled = await hosted.handle.cancel(uuid)
        except Exception as err:
            raise RpcError(INTERNAL_ERROR, f"cannot cancel the prompt: {err}") from err
        if cancelled:
            hosted.queued.pop(uuid, None)
            hosted.sends.pop(uuid, None)
        return {"cancelled": cancelled}

    async def hold(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "uuid"}`: holds a queued prompt, to be edited: it
        and every prompt after it not taken are withdrawn from Claude Code,
        newest first, and wait here (`held`) until `release`. Returns
        `{"held": true, "uuids": [...]}`, every prompt held, oldest first;
        or `{"held": false, "renamed": [{"old", "new"}], "uuids": [...],
        "error"?}` when Claude Code had taken it (or does not have it): the
        ones withdrawn before that was known were after it, and are sent
        again under new uuids; `uuids` are any still held (one that could
        not be sent again, with `error`)."""
        hosted = self._get(_str(params, "session"))
        uuid = _str(params, "uuid")
        assert uuid is not None
        async with hosted.holding:
            entries = list(hosted.queued.values())
            at = next((i for i, e in enumerate(entries) if e["uuid"] == uuid), None)
            if at is None or entries[at]["taken"]:
                return {"held": False, "renamed": [], "uuids": _held(hosted)}
            if not entries[at].get("held"):
                tail = [e for e in entries[at:] if not e["taken"] and not e.get("held")]
                refused = await self._withdraw(hosted, tail)
                if refused is not None:
                    return {"held": False, **refused}
            return {"held": True, "uuids": _held(hosted)}

    async def move(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "uuid", "to"}`: moves a queued prompt not taken to
        place `to` among those not taken (oldest 0; past the end, the
        last), #389. Claude Code cannot reorder its queue, so every prompt
        from the earlier of the two places on is withdrawn, newest first,
        and sent again in the new order under new uuids. While prompts are
        held (`hold`), those moved are held too, in the new order, and
        nothing is sent: `release` sends them (a move short of them sends
        the ones it moves again, ahead of them). Returns `{"moved": true,
        "order": [...], "renamed": [...], "uuids": [...], "error"?}`:
        `order` the prompts not taken, oldest first, under the uuids they
        had before `renamed`; `uuids` those held. Or `{"moved": false,
        "renamed", "uuids", "error"?}` when Claude Code had taken it, or
        took one it would pass (as `hold` answers then)."""
        hosted = self._get(_str(params, "session"))
        uuid = _str(params, "uuid")
        assert uuid is not None
        to = params.get("to")
        if not isinstance(to, int) or isinstance(to, bool) or to < 0:
            raise RpcError(INVALID_PARAMS, "to must be a place, 0 or more")
        async with hosted.holding:
            waiting = [e for e in hosted.queued.values() if not e["taken"]]
            at = next((i for i, e in enumerate(waiting) if e["uuid"] == uuid), None)
            if at is None:
                return {"moved": False, "renamed": [], "uuids": _held(hosted)}
            to = min(to, len(waiting) - 1)
            if to == at:
                return {"moved": True, "order": [e["uuid"] for e in waiting], "renamed": [], "uuids": _held(hosted)}
            # Held ones are a tail: one the move reaches stays held, and so
            # do those moved, to be released. Short of them, the ones
            # moved go again ahead of them.
            holding = bool(waiting[max(at, to)].get("held"))
            sent = [e for e in waiting[min(at, to) :] if not e.get("held")]
            refused = await self._withdraw(hosted, sent)
            if refused is not None:
                return {"moved": False, **refused}
            order = [e for e in waiting if e is not waiting[at]]
            order.insert(to, waiting[at])
            hosted.queued = _reordered(hosted.queued, [e["uuid"] for e in order])
            moved = {"moved": True, "order": [e["uuid"] for e in order]}
            if holding:
                return {**moved, "renamed": [], "uuids": _held(hosted)}
            try:
                renamed = await self._resend(hosted, [e for e in order if any(e is w for w in sent)])
            except _ResendFailed as failed:
                return {**moved, "renamed": failed.renamed, "uuids": _held(hosted), "error": failed.message}
            return {**moved, "renamed": renamed, "uuids": _held(hosted)}

    async def release(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "uuid", "text"?}`: sends the held prompts again, in
        order, each under a new uuid; the one `uuid` with `text` (the user's
        own) in place of what it had, when given. Returns `{"renamed":
        [{"old", "new"}]}`, and `error` when one could not be sent: it and
        those after it stay held. -32001 if `uuid` is not held."""
        hosted = self._get(_str(params, "session"))
        uuid = _str(params, "uuid")
        assert uuid is not None
        text = params.get("text")
        if text is not None and not isinstance(text, str):
            raise RpcError(INVALID_PARAMS, "text must be a string")
        refs = params.get("refs")
        if refs is not None and not isinstance(refs, str):
            raise RpcError(INVALID_PARAMS, "refs must be a string")
        async with hosted.holding:
            held = [e for e in hosted.queued.values() if e.get("held")]
            if not any(e["uuid"] == uuid for e in held):
                raise RpcError(NOT_FOUND, f"no held prompt {uuid}")
            edits: dict[str, Sent] = {}
            if text is not None:
                edits[uuid] = self._sent(hosted, uuid).edited(text, refs)
            renamed: list[dict[str, str]] = []
            try:
                renamed = await self._resend(hosted, held, edits)
            except _ResendFailed as failed:
                return {"renamed": failed.renamed, "error": failed.message}
            return {"renamed": renamed}

    async def deliver(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "holdId"}`: delivers a message from another session
        that the session holds (`holdId` null: every held one). Returns
        `{"outcome": str}`, as Claude Code says. -32001 if the session is
        not open."""
        hosted = self._get(_str(params, "session"))
        hold_id = _str(params, "holdId", optional=True)
        try:
            outcome = await hosted.handle.deliver(hold_id)
        except Exception as err:
            raise RpcError(INTERNAL_ERROR, f"cannot deliver the message: {err}") from err
        return {"outcome": outcome}

    async def interrupt(self, params: dict[str, Any]) -> dict[str, Any]:
        hosted = self._get(_str(params, "session"))
        await hosted.handle.interrupt()
        return {}

    async def stop(self, params: dict[str, Any]) -> dict[str, Any]:
        session = _str(params, "session")
        self._opening.pop(session or "", None)
        hosted = self.sessions.pop(session or "", None)
        if hosted is not None:
            await self._close(hosted)
        return {}

    async def answer(self, params: dict[str, Any]) -> dict[str, Any]:
        """strata-core's answer to a request: `{"session", "toolUseId",
        "decision": "allow" | "deny", "message"?, "answers"?, "planAppend"?,
        "interrupt"?}`.
        -32001 if the session no longer waits on it."""
        hosted = self._get(_str(params, "session"))
        tool_use_id = _str(params, "toolUseId")
        waiting = hosted.requests.get(tool_use_id or "")
        if waiting is None or waiting.answer.done():
            raise RpcError(NOT_FOUND, f"session {hosted.session} is not waiting on {tool_use_id}")
        decision = params.get("decision")
        if decision not in ("allow", "deny"):
            raise RpcError(INVALID_PARAMS, "decision must be allow or deny")
        message = params.get("message")
        answers = params.get("answers")
        if message is not None and not isinstance(message, str):
            raise RpcError(INVALID_PARAMS, "message must be a string")
        if answers is not None and (
            not isinstance(answers, list) or not all(isinstance(a, str) for a in answers)
        ):
            raise RpcError(INVALID_PARAMS, "answers must be a list of strings")
        plan_append = params.get("planAppend")
        if plan_append is not None and not isinstance(plan_append, str):
            raise RpcError(INVALID_PARAMS, "planAppend must be a string")
        waiting.answer.set_result(
            {
                "decision": decision,
                "message": message,
                "answers": answers,
                "planAppend": plan_append,
                "interrupt": params.get("interrupt") is True,
            }
        )
        return {}

    async def title(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "cwd"}`: the session's title (see `titles`), or
        `{"title": null}` when there is none to be had. Works whether or not
        the session is open."""
        session = _str(params, "session")
        cwd = _str(params, "cwd")
        assert session is not None and cwd is not None
        try:
            title = await self._backend.title(session, cwd)
        except Exception as err:
            log.warning("no title for session %s: %s", session, err)
            title = None
        return {"title": title}

    async def pull_request_text(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "cwd", "title", "brief", "issue", "branch", "base",
        "commits", "files"}`: a pull request's `{"title", "body"}` for the
        session's branch (see `pull_requests`). Works whether or not the
        session is open. An error when none could be written: strata-core
        falls back to the session's title and brief."""
        session = _str(params, "session")
        cwd = _str(params, "cwd")
        assert session is not None and cwd is not None
        facts = {k: params.get(k) for k in ("title", "brief", "issue", "branch", "base", "commits", "files")}
        try:
            text = await self._backend.pull_request_text(session, cwd, facts)
        except Exception as err:
            log.warning("no pull request text for session %s: %s", session, err)
            raise RpcError(INTERNAL_ERROR, f"cannot write the pull request: {err}") from err
        if text is None:
            raise RpcError(INTERNAL_ERROR, "the model wrote no pull request")
        title, body = text
        return {"title": title, "body": body}

    async def rename(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "cwd", "title"}`: gives Claude Code's session that
        name. A running session takes it through its process; one that is
        not running has it written into its transcript, which it reads when
        it next starts. Returns `{"renamed": "session" | "transcript" |
        null}`: null when there is no transcript to record it in yet (the
        session has not finished a turn), so strata-core sends it again
        later."""
        session = _str(params, "session")
        cwd = _str(params, "cwd")
        title = _str(params, "title")
        assert session is not None and cwd is not None and title is not None
        hosted = self.sessions.get(session)
        if hosted is not None:
            if not hosted.persisted:
                return {"renamed": None}
            try:
                if await hosted.handle.rename(title):
                    return {"renamed": "session"}
            except Exception as err:
                log.warning("session %s cannot be renamed while it runs: %s", session, err)
            # A Claude Code that does not take renames: the transcript still
            # carries it to `claude --resume` and the next start.
        try:
            stored = await self._backend.store_title(session, cwd, title)
        except Exception as err:
            raise RpcError(INTERNAL_ERROR, f"cannot rename the session: {err}") from err
        return {"renamed": "transcript" if stored else None}

    async def set_model(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "model"}`: switches the open session's model (an
        alias or a full id; null or "default" for Claude Code's default).
        -32001 if the session is not open: strata-core keeps the model for
        its next start."""
        hosted = self._get(_str(params, "session"))
        model = params.get("model")
        if model is not None and (not isinstance(model, str) or not model):
            raise RpcError(INVALID_PARAMS, "model must be a non-empty string or null")
        try:
            await hosted.handle.set_model(None if model == "default" else model)
        except Exception as err:
            raise RpcError(INTERNAL_ERROR, f"Claude Code did not take the model: {err}") from err
        return {}

    async def set_mode(self, params: dict[str, Any]) -> dict[str, Any]:
        """`{"session", "mode"}`: switches the open session's permission
        mode. Returns `{"applied": false}`, with nothing changed, for bypass
        in a session that was not started in it (Claude Code needs a
        restart for that), else `{"applied": true}`. -32001 if the session
        is not open."""
        hosted = self._get(_str(params, "session"))
        mode = _mode(params, "mode")
        assert mode is not None
        try:
            applied = await hosted.handle.set_mode(mode)
        except Exception as err:
            raise RpcError(
                INTERNAL_ERROR, f"Claude Code did not take the permission mode: {err}"
            ) from err
        if applied and mode == BYPASS:
            log.warning("session %s is in bypass: every tool runs unasked", hosted.session)
        return {"applied": applied}

    async def stop_all(self) -> None:
        """Closes every session (the sidecar is shutting down), so no Claude
        Code process outlives it."""
        sessions = list(self.sessions.values())
        self.sessions.clear()
        await asyncio.gather(*(self._close(h) for h in sessions), return_exceptions=True)

    # ---- Inside ----

    def _get(self, session: str | None) -> Hosted:
        hosted = self.sessions.get(session or "")
        if hosted is None:
            raise RpcError(NOT_FOUND, f"no open session {session}")
        return hosted

    async def _send(
        self,
        hosted: Hosted,
        prompt: str,
        uuid: str | None = None,
        text: str = "",
        content: list[dict[str, Any]] | None = None,
        attached: list[dict[str, Any]] | None = None,
    ) -> dict[str, Any]:
        # Not while a hold or release is under way: whether it waits behind
        # held prompts is only known once that is done.
        async with hosted.holding:
            return await self._send_now(hosted, prompt, uuid, text, content, attached)

    async def _send_now(
        self,
        hosted: Hosted,
        prompt: str,
        uuid: str | None,
        text: str,
        content: list[dict[str, Any]] | None,
        attached: list[dict[str, Any]] | None,
    ) -> dict[str, Any]:
        # Before it goes: Claude Code may report it taken before `send`
        # returns.
        if uuid is not None:
            queue_prompt(hosted.queued, uuid, text, int(time.time() * 1000), attached)
            hosted.sends[uuid] = Sent(prompt, text, content)
            for gone in set(hosted.sends) - set(hosted.queued):
                del hosted.sends[gone]
            # Prompts are held (to be edited): this one waits behind them.
            if any(e.get("held") for e in hosted.queued.values() if e["uuid"] != uuid):
                hosted.queued[uuid]["held"] = True
                return {"held": True}
        hosted.busy = True
        try:
            if content is not None:
                await hosted.handle.send(prompt, uuid, content)
            elif uuid is None:
                await hosted.handle.send(prompt)
            else:
                await hosted.handle.send(prompt, uuid)
        except Exception as err:
            hosted.busy = False
            if uuid is not None:
                hosted.queued.pop(uuid, None)
                hosted.sends.pop(uuid, None)
            raise RpcError(INTERNAL_ERROR, f"cannot send the prompt: {err}") from err
        return {}

    async def _withdraw(self, hosted: Hosted, tail: list[dict[str, Any]]) -> dict[str, Any] | None:
        """Holds `tail` (prompts not taken, oldest first): each is withdrawn
        from Claude Code, newest first, so none overtakes another. Returns
        None once all are; else, when Claude Code had taken one (and so
        every one before it), `{"renamed", "uuids", "error"?}`: the ones
        withdrawn before that was known were after it, and are sent again
        under new uuids; `uuids` are any still held."""
        # Marked first: their `cancelled` may come before the answer.
        for e in tail:
            e["held"] = True
        withdrawn: list[dict[str, Any]] = []
        refused = False
        for e in reversed(tail):
            try:
                ok = await hosted.handle.cancel(e["uuid"])
            except Exception as err:
                log.info("cannot withdraw %s to hold it: %s", e["uuid"], err)
                ok = False
            if not ok:
                refused = True
                break
            withdrawn.append(e)
        if not refused:
            return None
        for e in tail:
            if e not in withdrawn:
                e.pop("held", None)
        try:
            renamed = await self._resend(hosted, list(reversed(withdrawn)))
        except _ResendFailed as failed:
            # The session is going: what stays held is given back with it.
            return {"renamed": failed.renamed, "uuids": _held(hosted), "error": failed.message}
        return {"renamed": renamed, "uuids": _held(hosted)}

    def _sent(self, hosted: Hosted, uuid: str) -> Sent:
        sent = hosted.sends.get(uuid)
        if sent is None:
            # Kept since this host started; one from before has its text.
            entry = hosted.queued[uuid]
            if entry.get("truncated") or entry.get("attachments"):
                raise RpcError(INTERNAL_ERROR, "this host no longer has the whole prompt to send again")
            sent = Sent(entry["prompt"], entry["prompt"])
        return sent

    async def _resend(
        self,
        hosted: Hosted,
        entries: list[dict[str, Any]],
        edits: dict[str, Sent] | None = None,
    ) -> list[dict[str, str]]:
        """Sends `entries` (held, oldest first) again, each under a new uuid
        in its old place in `queued`, with `edits` by old uuid. Returns the
        renames. Raises `_ResendFailed` when one cannot be sent: it and
        those after it stay held, under their old uuids."""
        edits = edits or {}
        renamed: list[dict[str, str]] = []
        for e in entries:
            old = e["uuid"]
            try:
                sent = edits.get(old) or self._sent(hosted, old)
            except RpcError as err:
                raise _ResendFailed(renamed, err.message) from err
            new = str(uuids.uuid4())
            entry = {**e, "uuid": new, "taken": False}
            entry.pop("held", None)
            if old in edits:
                entry["prompt"] = sent.text[:MAX_QUEUED_TEXT]
                entry["truncated"] = len(sent.text) > MAX_QUEUED_TEXT
            # In its old place: Claude Code may report it before `send`
            # returns.
            original = hosted.sends.pop(old, None)
            hosted.queued = _renamed(hosted.queued, old, new, entry)
            hosted.sends[new] = sent
            hosted.busy = True
            try:
                if sent.content is not None:
                    await hosted.handle.send(sent.prompt, new, sent.content)
                else:
                    await hosted.handle.send(sent.prompt, new)
            except Exception as err:
                hosted.queued = _renamed(hosted.queued, new, old, e)
                hosted.sends.pop(new, None)
                if original is not None:
                    hosted.sends[old] = original
                raise _ResendFailed(renamed, f"cannot send the prompt: {err}") from err
            renamed.append({"old": old, "new": new})
        return renamed

    async def _close(self, hosted: Hosted) -> None:
        log.info("closing session %s", hosted.session)
        hosted.closing = True
        try:
            await hosted.handle.close()
        finally:
            if hosted.pump is not None:
                await asyncio.gather(hosted.pump, return_exceptions=True)

    async def _ask(
        self, session: str, tool: str, input: dict[str, Any], context: dict[str, Any]
    ) -> dict[str, Any]:
        """One permission request or question from a session: reported to
        strata-core, then waited on until it answers. Cancelled (the turn
        was interrupted, the session closed), it is withdrawn."""
        hosted = self.sessions.get(session)
        tool_use_id = context.get("toolUseId")
        if hosted is None or not isinstance(tool_use_id, str) or not tool_use_id:
            return {"decision": "deny", "message": "strata cannot ask about this tool call."}
        request = {**context, "tool": tool, "input": input}
        waiting = Waiting(request, asyncio.get_running_loop().create_future())
        hosted.requests[tool_use_id] = waiting
        settled = False
        try:
            try:
                reply = await self._request(session, request)
            except RpcError as err:
                # strata-core refused it (a tool name it does not accept,
                # too many waiting): nothing may run unasked.
                log.warning("strata-core refused a request from %s: %s", session, err.message)
                settled = True
                return {"decision": "deny", "message": f"strata refused this request: {err.message}"}
            except Exception as err:
                log.exception("cannot report a request from %s", session)
                settled = True
                return {"decision": "deny", "message": f"strata cannot ask about this tool call: {err}"}
            if reply is not None and isinstance(reply.get("answer"), dict):
                if not waiting.answer.done():
                    waiting.answer.set_result(reply["answer"])
            answer = await waiting.answer
            settled = True
            return answer
        finally:
            if hosted.requests.get(tool_use_id) is waiting:
                del hosted.requests[tool_use_id]
            if not settled and not hosted.closing:
                task = asyncio.get_running_loop().create_task(
                    self._report(
                        "agent.host.withdraw", {"session": session, "toolUseId": tool_use_id}
                    )
                )
                self._tasks.add(task)
                task.add_done_callback(self._tasks.discard)

    async def _request(self, session: str, request: dict[str, Any]) -> dict[str, Any] | None:
        """Reports a request. `None` while strata-core is away: the next
        attach carries it."""
        async with self._report_lock:
            core = self._core
            if core is None or core.closed:
                return None
            try:
                return await core.call("agent.host.request", {"session": session, **request})
            except ConnectionClosed:
                return None

    async def _design(self, session: str, action: str, path: str | None) -> Any:
        """A session's agent opens or closes its design (the `strata` MCP
        server's tools): `agent.host.design`, and strata-core's answer.
        Raises `RpcError` when strata-core refuses it (a path it does not
        accept), and `RuntimeError` while strata-core is away: unlike a
        report, this cannot wait for the next attach."""
        params: dict[str, Any] = {"session": session, "action": action}
        if path is not None:
            params["path"] = path
        # In order with the session's reports.
        async with self._report_lock:
            core = self._core
            if core is None or core.closed:
                raise RuntimeError("strata-core is not connected; try again shortly")
            try:
                return await core.call("agent.host.design", params)
            except ConnectionClosed:
                raise RuntimeError("strata-core went away; try again shortly") from None

    async def _intake(self, session: str, action: str, args: dict[str, Any]) -> Any:
        """An intake session's orchestrator calls one of its tools (the
        `strata` MCP server's intake tools): `agent.host.intake`, and
        strata-core's answer. Raises as `_design` does."""
        params: dict[str, Any] = {**args, "session": session, "action": action}
        # A GitHub read takes seconds and orders nothing, and a message
        # waits for the user's Send: they go beside the reports, not between
        # them, so they hold none of them up.
        unordered = action in GITHUB_ACTIONS or action in WAITING_ACTIONS
        ordered = self._report_lock if not unordered else contextlib.nullcontext()
        async with ordered:
            core = self._core
            if core is None or core.closed:
                raise RuntimeError("strata-core is not connected; try again shortly")
            try:
                return await core.call("agent.host.intake", params)
            except ConnectionClosed:
                raise RuntimeError("strata-core went away; try again shortly") from None

    async def _session_tool(self, session: str, action: str, args: dict[str, Any]) -> Any:
        """A regular session's agent calls one of its proposal tools (the
        `strata` MCP server's, `proposals`): `agent.host.session`, and
        strata-core's answer. Raises as `_design` does."""
        params: dict[str, Any] = {**args, "session": session, "action": action}
        async with self._report_lock:
            core = self._core
            if core is None or core.closed:
                raise RuntimeError("strata-core is not connected; try again shortly")
            try:
                return await core.call("agent.host.session", params)
            except ConnectionClosed:
                raise RuntimeError("strata-core went away; try again shortly") from None

    async def _update_commands(self, hosted: Hosted) -> None:
        """Tells strata-core the session's slash commands, when they
        changed."""
        commands = merge(getattr(hosted.handle, "commands", None) or [], hosted.init)
        if commands == hosted.commands:
            return
        hosted.commands = commands
        await self._report(
            "agent.host.commands", {"session": hosted.session, "commands": commands}
        )

    async def _pump(self, hosted: Hosted) -> None:
        """Forwards one session's messages until it ends."""
        error: str | None = None
        await self._update_commands(hosted)
        try:
            async for whole in hosted.handle.messages():
                # Bounded for the socket; strata-core is told when it was
                # cut.
                message, truncated = fit(whole)
                track_task(hosted.tasks, whole, int(time.time() * 1000))
                track_queued(hosted.queued, whole)
                if message.get("type") == "result":
                    hosted.busy = False
                    hosted.persisted = True
                    hosted.last_result = message
                params: dict[str, Any] = {"session": hosted.session, "message": message}
                if truncated:
                    params["truncated"] = True
                await self._report("agent.host.message", params)
                if whole.get("type") == "system" and whole.get("subtype") == "init":
                    data = whole.get("data")
                    hosted.init = data if isinstance(data, dict) else {}
                    await self._update_commands(hosted)
        except Exception as err:
            log.exception("session %s failed", hosted.session)
            error = str(err) or repr(err)
        if hosted.closing:
            return
        error = error or hosted.handle.error
        log.info("session %s ended by itself%s", hosted.session, f": {error}" if error else "")
        if self.sessions.get(hosted.session) is hosted:
            del self.sessions[hosted.session]
            self._opening.pop(hosted.session, None)
        await self._report("agent.host.closed", {"session": hosted.session, "error": error})
