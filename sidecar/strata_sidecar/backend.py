"""The seam between the host and the Agent SDK.

The host only needs to open a session, send it prompts, interrupt it, close
it, read what it says and answer what it asks. `claude.ClaudeBackend` does
that with the SDK; the tests use a fake, so they never start Claude Code or
reach the API.
"""

from __future__ import annotations

from collections.abc import AsyncIterator, Awaitable, Callable
from typing import Any, Protocol

# Claude Code's permission modes, as the SDK names them.
MODES = ("default", "acceptEdits", "plan", "auto", "dontAsk", "bypassPermissions")
BYPASS = "bypassPermissions"

# Asks the user about one tool call and waits for the answer:
# `ask(tool, input, context)`, where `context` has the call's `toolUseId` and
# whichever of `title`, `description`, `blockedPath`, `decisionReason` and
# `agentId` the SDK gave, and `truncated: true` when `input` was cut short
# (the tool runs with the whole of it). The answer is `{"decision": "allow" | "deny",
# "message"?, "answers"?, "interrupt"?}` (see `Host.answer`).
Ask = Callable[[str, dict[str, Any], dict[str, Any]], Awaitable[dict[str, Any]]]

# Opens or closes the session's design through strata-core (design mode):
# `design(action, path)`, `action` "open" (with a path) or "close". Returns
# strata-core's answer; raises `core.RpcError` when it refuses (see
# `design.Design`).
Design = Callable[[str, str | None], Awaitable[Any]]

# An intake session's tools reach strata-core (project intake):
# `intake_tool(action, args)`, `action` one of `refresh_snapshot`,
# `get_brief`, `get_diff_stat`, `search_history`, `github_search`,
# `github_get`, `github_create_issue`, `github_update_issue`,
# `github_close_duplicate`, `propose_session` or `park_idea` with its
# arguments. Returns strata-core's answer; raises `core.RpcError` when it
# refuses.
IntakeTool = Callable[[str, dict[str, Any]], Awaitable[Any]]
# A regular session's proposal tools reach strata-core (session
# proposals): `session_tool(action, args)`, `action` one of `get_snapshot`,
# `get_brief`, `search_history` or `propose_session`, as `IntakeTool`.
SessionTool = Callable[[str, dict[str, Any]], Awaitable[Any]]
# The intake actions that read GitHub (the writes only read it, and show
# the user a card): they take seconds and order nothing, so the host sends
# them beside its reports rather than between them (`Host._intake`).
GITHUB_ACTIONS = frozenset(
    {"github_search", "github_get", "github_create_issue", "github_update_issue", "github_close_duplicate"}
)
# The intake actions that wait for the user (the hook on `SendMessage`
# waits for the card's Send): they too go beside the reports, which must
# not wait that long (`Host._intake`).
WAITING_ACTIONS = frozenset({"send_message"})


class Session(Protocol):
    """One open Claude Code session."""

    async def send(
        self, prompt: str, uuid: str | None = None, content: list[dict[str, Any]] | None = None
    ) -> None:
        """Sends a prompt. Returns once it is sent, not when the turn ends.
        With `uuid`, Claude Code reports what becomes of it under that id
        (`command_lifecycle` messages), and `cancel` can withdraw it. With
        `content` (the SDK's blocks: text and images, `attachments`), those
        are sent rather than `prompt`."""

    async def cancel(self, uuid: str) -> bool:
        """Withdraws the prompt sent with `uuid` if the session has not
        taken it yet (it waits behind a running turn). True when it was
        withdrawn; False when it was already taken, or is unknown."""

    async def deliver(self, hold_id: str | None) -> str:
        """Delivers a message from another session that the session holds
        (a `peer_message_hold` message said so), as the person's own answer.
        `hold_id` is the hold's handle where its messages had one; without
        it every held message is let in. Returns what Claude Code says
        became of it: `delivered`, `waiting`, `not-decidable`, `gone`, ...."""

    async def interrupt(self) -> None:
        """Stops the running turn; the session stays open."""

    async def rename(self, title: str) -> bool:
        """Renames the running session, through its process (as Claude
        Code's `/rename` does). False if it refused."""

    async def set_model(self, model: str | None) -> None:
        """Switches the running session to `model` (an alias such as
        `sonnet`, or a full model id) from its next request on; `None` goes
        back to Claude Code's default."""

    async def set_mode(self, mode: str) -> bool:
        """Switches the running session's permission mode (one of `MODES`).
        False, with nothing changed, for `bypassPermissions` in a session
        that was not started allowing it: Claude Code only takes it from a
        session started with it, so it needs a restart."""

    async def close(self) -> None:
        """Ends the session. `messages()` then ends."""

    def messages(self) -> AsyncIterator[dict[str, Any]]:
        """Everything the session says, as wire JSON (see `wire`), until it
        ends: closed, or Claude Code exited. Iterated once."""
        ...

    @property
    def error(self) -> str | None:
        """Why the session ended, if it ended by itself with an error."""
        ...

    @property
    def commands(self) -> list[dict[str, str]]:
        """Its slash commands as the SDK's server info describes them, once
        open: `{"name", "description", "hint"}` (`commands.described`)."""
        ...


class Backend(Protocol):
    async def open(
        self,
        session: str,
        cwd: str,
        resume: bool,
        ask: Ask,
        model: str | None = None,
        mode: str | None = None,
        design_tool: Design | None = None,
        intake_snapshot: str | None = None,
        intake_tool: IntakeTool | None = None,
        plan_exit: str | None = None,
        session_tool: SessionTool | None = None,
    ) -> Session:
        """Starts Claude Code in `cwd` with the session id `session`: a new
        session, or (`resume`) the existing one with that id, from its
        transcript. Raises if it cannot be started. Whenever Claude Code
        wants a tool its settings do not already allow, or has a question
        for the user, the session calls `ask` and waits.

        `model` and `mode` (one of `MODES`) are what it starts with; `None`
        leaves them to Claude Code's settings. A session in plan mode
        leaves it, once its plan is approved, for `plan_exit` (never bypass;
        `None`: Claude Code's settings). The session opens and closes
        its design with `design_tool` (design mode); without it, it has no
        design tools.

        With `intake_snapshot`, it is a project's intake conversation
        (`intake`): read-only tools whatever the user's settings allow, and
        the intake guidance and that snapshot after Claude Code's own system
        prompt. Its orchestrator's tools call `intake_tool`; without it, it
        has none.

        A regular session's proposal tools (`proposals`) call
        `session_tool`, beside its design tools; without it, or without
        `design_tool`, it has none."""
        ...

    async def title(self, session: str, cwd: str) -> str | None:
        """The session's title: the one its transcript has (Claude Code's own,
        or a rename's), else one asked for from its first exchange. `None`
        if there is none to be had."""
        ...

    async def pull_request_text(
        self, session: str, cwd: str, facts: dict[str, Any]
    ) -> tuple[str, str] | None:
        """A title and body for a pull request from the session's branch
        (`pull_requests`), written from `facts` (strata-core's: the brief,
        the commits, the files) and the session's last reply, with a
        separate call that leaves the session alone. `None` if none was
        written."""
        ...

    async def store_title(self, session: str, cwd: str, title: str) -> bool:
        """Writes the title into the session's transcript, for a session
        that is not running: it takes it when it next starts. False if the
        session has no transcript yet."""
        ...
