"""The real backend: Claude Code sessions through the Agent SDK.

Authentication is whatever the Claude Code CLI finds on this machine: the
login `claude` already has (as editor integrations such as claude-code.nvim
use it), or an API key in the environment. strata adds none of its own.

Each session is one `ClaudeSDKClient`, and so one Claude Code process. The
SDK wants a client connected and disconnected from the same task, so each
session has an owner task that does both and runs the commands (prompt,
cancel, interrupt, rename, model, mode, close) it is sent; another task reads
the messages.

A session starts with the model and permission mode strata-core gives it,
or Claude Code's own (from the user's settings) without them, and switches
either while it runs (`set_model`, `set_permission_mode`). One that starts in
plan mode starts in the mode it leaves plan for (`plan_exit`, else the
user's settings) and is switched to plan before its first prompt: Claude
Code returns to the mode it was in before plan, and a session started in plan
would return to `default` (`start_mode`). Bypass is the
exception: Claude Code takes it only from a session started allowing it
(`--allow-dangerously-skip-permissions`), and strata passes that only to a
session that starts in it, so a switch into it needs a restart.

Each session runs with Claude Code's own system prompt, with design mode's
guidance appended, and the `strata` MCP server (`design`), whose tools open
and close the session's design through strata-core. An intake session
(`intake`) has read-only tools instead, the `strata` server's intake tools
(`intake.server`), and the intake guidance and its snapshot appended; and
`ListAgents` and `SendMessage`, the latter behind strata's hook
(`intake.hooks`), which waits for the user's Send.
"""

from __future__ import annotations

import asyncio
import json
import logging
import os
import re
import warnings
from collections.abc import AsyncIterator
from typing import Any

from claude_agent_sdk import (
    CanUseToolShadowedWarning,
    ClaudeAgentOptions,
    CLIJSONDecodeError,
    ClaudeSDKClient,
    create_sdk_mcp_server,
    PermissionResult,
    PermissionResultAllow,
    PermissionResultDeny,
    ProcessError,
    ResultMessage,
    SystemMessage,
    ToolPermissionContext,
    get_session_info,
    get_session_messages,
    query,
    rename_session,
)

# The SDK's own transcript reader: it knows where Claude Code keeps a
# session's file (`plan_file`). Internal, so guarded where used.
from claude_agent_sdk._internal import sessions

from . import __version__, design, intake, proposals, pull_requests, scope, titles
from .backend import BYPASS, Ask, Design, IntakeTool, SessionTool
from .commands import described
from .wire import MAX_STRING, fit, to_wire

log = logging.getLogger(__name__)

# How long a running session gets to take a rename.
RENAME_TIMEOUT = 10.0
# How long, after its first reply, a session's transcript is watched for a
# title Claude Code gives it, before one is asked for: seconds between looks.
TITLE_LOOKS = (0.0, 1.0, 2.0)
# The model titles are asked of.
TITLE_MODEL = "haiku"
# The model pull request text is asked of: a body worth reading.
PULL_REQUEST_MODEL = "sonnet"
# How long a closing session gets to shut Claude Code down.
CLOSE_TIMEOUT = 10.0
# How long Claude Code gets to say how full the context is.
CONTEXT_TIMEOUT = 10.0
# A request's input as strata-core is shown it, in bytes (it takes up to
# 256 KiB).
MAX_REQUEST_INPUT = 128 * 1024
# The largest single message read from Claude Code, in bytes. The SDK's
# default (1 MiB) is less than one tool result holding a screenshot or a
# long command's output, and a message over it ends the session. Bounded
# all the same: the whole message is held in memory until it is parsed.
# (Messages are cut down to size again before strata-core sees them.)
MAX_MESSAGE = 64 * 1024 * 1024

# The design, proposal and intake tools are allowed outright on purpose
# (`design.TOOLS`, `proposals.TOOLS`, `intake.TOOLS`), which the SDK warns
# shadows the permission callback; every other tool still reaches it.
for _tools in (design.TOOLS, [*design.TOOLS, *proposals.TOOLS], intake.TOOLS):
    warnings.filterwarnings(
        "ignore",
        message="can_use_tool will not be invoked for: " + ", ".join(_tools) + r"\.",
        category=CanUseToolShadowedWarning,
    )


# The context fields strata-core takes, by their SDK names.
_CONTEXT = [
    ("title", "title"),
    ("description", "description"),
    ("blockedPath", "blocked_path"),
    ("decisionReason", "decision_reason"),
    ("agentId", "agent_id"),
]


def context(ctx: ToolPermissionContext) -> dict[str, Any]:
    """What strata-core shows about a permission request, besides the tool
    and its input."""
    out: dict[str, Any] = {"toolUseId": ctx.tool_use_id or ""}
    for key, attr in _CONTEXT:
        value = getattr(ctx, attr, None)
        if isinstance(value, str) and value:
            out[key] = value[:MAX_STRING]
    return out


def permission_result(input: dict[str, Any], answer: dict[str, Any]) -> PermissionResult:
    """The SDK's result for strata's answer. A question (`AskUserQuestion`)
    is allowed with its answers added to its input, keyed by each question's
    text, as Claude Code reads them. An approved plan (`ExitPlanMode`) with
    `planAppend` is allowed with that after its plan: the agent reads it in
    the tool's result as the plan the user edited."""
    if answer.get("decision") == "allow":
        append = answer.get("planAppend")
        if isinstance(append, str) and append.strip():
            plan = input.get("plan")
            plan = plan.rstrip() if isinstance(plan, str) else ""
            return PermissionResultAllow(
                updated_input={**input, "plan": f"{plan}\n\n{append}" if plan else append}
            )
        answers = answer.get("answers")
        if not isinstance(answers, list):
            return PermissionResultAllow()
        questions = input.get("questions")
        if isinstance(questions, list):
            texts = [q.get("question", "") if isinstance(q, dict) else "" for q in questions]
        else:
            texts = [input.get("question", "")]
        keyed = {str(text): str(a) for text, a in zip(texts, answers, strict=False)}
        return PermissionResultAllow(updated_input={**input, "answers": keyed})
    return PermissionResultDeny(
        message=str(answer.get("message") or "The user denied this tool call."),
        interrupt=bool(answer.get("interrupt", False)),
    )


# The tool whose input is a plan for the user to read (#378).
PLAN_TOOL = "ExitPlanMode"
PLAN_MODE = "plan"


def fit_request(tool: str, input: dict[str, Any]) -> tuple[Any, bool]:
    """A request's input as strata-core is shown it, and whether it was cut.
    `fit` cuts every string to `MAX_STRING` characters; an `ExitPlanMode`
    plan is kept whole while the input fits `MAX_REQUEST_INPUT`."""
    if tool == PLAN_TOOL and isinstance(input.get("plan"), str):
        try:
            size = len(json.dumps(input, separators=(",", ":")).encode())
        except (TypeError, ValueError):
            size = MAX_REQUEST_INPUT + 1
        if size <= MAX_REQUEST_INPUT:
            return input, False
    return fit(input, MAX_REQUEST_INPUT)


# The tools that write a file, and the input naming it.
DESIGN_WRITES = {"Write": "file_path", "Edit": "file_path", "MultiEdit": "file_path"}
# Where designs go in a worktree (design.GUIDANCE).
DESIGN_DIR = ".strata/design"
# A plan file's name, as Claude Code makes them (`<words>-<words>`).
_SLUG = re.compile(r"[a-z0-9][a-z0-9-]{0,127}")


def start_mode(mode: str | None, plan_exit: str | None) -> tuple[str | None, bool]:
    """The mode Claude Code is started in for `mode`, and whether it is
    switched to plan mode before its first prompt: a session in plan mode
    starts in `plan_exit` (`None`, or plan itself: the user's settings),
    never bypass, so that approving its plan leads there."""
    if mode != PLAN_MODE:
        return mode, False
    if plan_exit in (PLAN_MODE, BYPASS):
        plan_exit = None
    return plan_exit, True


# Each session's permission mode as Claude Code last reported it (its init
# and status messages), else the mode it was started in: the permission
# callback is not told the mode.
MODES: dict[str, str] = {}


def reported_mode(message: Any) -> str | None:
    """The permission mode a message reports, if it is a system message
    that has one (`init`, and `status` on a change)."""
    if not isinstance(message, SystemMessage) or not isinstance(message.data, dict):
        return None
    mode = message.data.get("permissionMode")
    return mode if isinstance(mode, str) else None


def writes_a_design(tool: str, input: dict[str, Any], cwd: str) -> bool:
    """`tool` writes only a file under the worktree's `.strata/design/`
    (symlinks resolved, so none leads out of it; `.strata` and its
    `design` must be the worktree's own directories, not symlinks)."""
    field = DESIGN_WRITES.get(tool)
    path = input.get(field) if field else None
    if not isinstance(path, str) or not path:
        return False
    root = os.path.realpath(os.path.join(cwd, DESIGN_DIR))
    if root != os.path.join(os.path.realpath(cwd), DESIGN_DIR):
        return False
    target = os.path.realpath(os.path.join(cwd, path))
    return target != root and os.path.commonpath([root, target]) == root


def plan_file(session: str, cwd: str) -> str | None:
    """The plan a session in plan mode wrote, when its `ExitPlanMode` call
    does not carry it (Claude Code 2.1.353 sends `{}` and keeps the plan in
    a file): `plans/<slug>.md` in Claude Code's config directory, the slug
    the session's transcript records. `None` without one."""
    try:
        text = sessions._read_session_file(session, cwd)
    except Exception as err:
        log.info("cannot read the transcript of %s: %s", session, err)
        return None
    slug = None
    for line in reversed((text or "").splitlines()):
        try:
            entry = json.loads(line)
        except ValueError:
            continue
        value = entry.get("slug") if isinstance(entry, dict) else None
        if isinstance(value, str) and _SLUG.fullmatch(value):
            slug = value
            break
    if slug is None:
        return None
    path = sessions._get_claude_config_home_dir() / "plans" / f"{slug}.md"
    try:
        with open(path, encoding="utf-8") as f:
            plan = f.read(MAX_REQUEST_INPUT)
    except OSError:
        return None
    return plan if plan.strip() else None


def can_use_tool(
    ask: Ask,
    session: str | None = None,
    cwd: str | None = None,
    designs: bool = False,
    proposing: bool = False,
):
    """The SDK's permission callback: asks strata (through the host) and
    waits for the user's answer. Nothing is allowed here without one; what
    the user's own settings allow never reaches this. Two exceptions, with
    `designs` (design mode): while the session is in plan mode (`MODES`),
    writing a design under the worktree's `.strata/design/`, and the
    `strata` server's `design_open` and `design_close`, are allowed without
    asking, as plan mode would otherwise ask for each revision (its
    `allowed_tools` do not reach MCP tools there); and an `ExitPlanMode`
    call without its plan gets the session's plan file (`plan_file`).
    With `proposing` (session proposals), the `strata` server's proposal
    tools are allowed in plan mode too: they read, or only show a card."""

    async def callback(
        tool: str, input: dict[str, Any], ctx: ToolPermissionContext
    ) -> PermissionResult:
        if (
            designs
            and cwd is not None
            and session is not None
            and MODES.get(session) == PLAN_MODE
            and (tool in design.TOOLS or writes_a_design(tool, input, cwd))
        ):
            return PermissionResultAllow()
        if proposing and session is not None and MODES.get(session) == PLAN_MODE and tool in proposals.TOOLS:
            return PermissionResultAllow()
        if tool == PLAN_TOOL and session and cwd and not input.get("plan"):
            plan = await asyncio.to_thread(plan_file, session, cwd)
            if plan is not None:
                input = {**input, "plan": plan}
        # strata-core is shown the input cut short; the tool runs with the
        # whole of it, so it is told when they differ. A plan goes whole when
        # it fits: strata-core shows it as a page to read and pin notes to.
        shown, truncated = fit_request(tool, input)
        about = context(ctx)
        if truncated:
            about["truncated"] = True
        answer = await ask(tool, shown, about)
        return permission_result(input, answer)

    return callback


async def rename_running(client: Any, session: str, title: str) -> bool:
    """Renames a running session through its process, as Claude Code's own
    `/rename` does: the `rename_session` control request, which also makes
    it the name other sessions message it by. `source: host` counts it as
    the user's rename; `session_id` makes Claude Code refuse it if the
    process has moved to another session.

    The request is Claude Code's, not yet the Python SDK's (claude-code.nvim
    sends it the same way), so it goes through the SDK's internal control
    channel. False when that is missing or Claude Code refuses it (an older
    one that does not know it): the caller then records the title in the
    transcript instead."""
    control = getattr(client, "_query", None)
    send = getattr(control, "_send_control_request", None)
    if send is None:
        return False
    request = {"subtype": "rename_session", "title": title, "source": "host", "session_id": session}
    try:
        await send(request, timeout=RENAME_TIMEOUT)
    except Exception as err:
        log.info("Claude Code did not take the rename of %s: %s", session, err)
        return False
    return True


async def cancel_queued(client: Any, uuid: str) -> bool:
    """Withdraws a prompt sent with `uuid` that the session has not taken
    yet: Claude Code's `cancel_async_message` control request, through the
    SDK's internal control channel as `rename_running` sends its own. True
    when it was withdrawn and will not run; False when it was already taken
    (or Claude Code does not know the request)."""
    control = getattr(client, "_query", None)
    send = getattr(control, "_send_control_request", None)
    if send is None:
        return False
    request = {"subtype": "cancel_async_message", "message_uuid": uuid}
    try:
        response = await send(request, timeout=RENAME_TIMEOUT)
    except Exception as err:
        log.info("Claude Code did not take the cancel of %s: %s", uuid, err)
        return False
    return isinstance(response, dict) and response.get("cancelled") is True


async def deliver_held(client: Any, hold_id: str | None) -> str:
    """Delivers a held message from another session. With its `hold_id`:
    Claude Code's `decide_held_peer_message` control request (`decision`
    `deliver`), meant for a person's own press, through the SDK's internal
    control channel as `cancel_queued` sends its own. Without one (an older
    Claude Code): `apply_flag_settings` accepting messages from other
    sessions for a moment, which releases every held one, then back to the
    user's own setting. Returns Claude Code's `outcome` (`delivered` when it
    says nothing)."""
    control = getattr(client, "_query", None)
    send = getattr(control, "_send_control_request", None)
    if send is None:
        raise RuntimeError("this Agent SDK has no control channel")
    if hold_id is not None:
        request = {"subtype": "decide_held_peer_message", "hold_id": hold_id, "decision": "deliver"}
        response = await send(request, timeout=RENAME_TIMEOUT)
        outcome = response.get("outcome") if isinstance(response, dict) else None
        return outcome if isinstance(outcome, str) else "delivered"
    accept = {"subtype": "apply_flag_settings", "settings": {"crossSessionInbound": "accept"}}
    await send(accept, timeout=RENAME_TIMEOUT)
    restore = {"subtype": "apply_flag_settings", "settings": {"crossSessionInbound": None}}
    await send(restore, timeout=RENAME_TIMEOUT)
    return "delivered"


async def user_message(
    prompt: str | list[dict[str, Any]], uuid: str | None
) -> AsyncIterator[dict[str, Any]]:
    """A prompt as the one user message `client.query` streams, with the
    uuid strata-core gave it: Claude Code keeps it as the transcript entry's
    `uuid` (or a mid-turn `queued_command`'s `source_uuid`) and reports the
    prompt's progress under it (`command_lifecycle`). `prompt` is its text,
    or its content blocks (text and images: `attachments`)."""
    message: dict[str, Any] = {
        "type": "user",
        "message": {"role": "user", "content": prompt},
        "parent_tool_use_id": None,
    }
    if uuid is not None:
        message["uuid"] = uuid
    yield message


def wants_context(message: dict[str, Any]) -> bool:
    """A message after which the session's context is asked about: a turn's
    result, or a compaction's boundary (the context shrank)."""
    kind = message.get("type")
    return kind == "result" or (kind == "system" and message.get("subtype") == "compact_boundary")


def context_message(usage: Any) -> dict[str, Any] | None:
    """`get_context_usage`'s answer as the message strata-core reads
    (`{"type": "strata_context", ...}`): the tokens in the context, the
    model's window, and the point Claude Code compacts at (`null` while
    auto-compact is off). The breakdown by category is left out. `None`:
    an answer without the tokens."""
    if not isinstance(usage, dict):
        return None
    tokens, window = usage.get("totalTokens"), usage.get("rawMaxTokens")
    if not isinstance(tokens, int) or not isinstance(window, int):
        return None
    threshold = usage.get("autoCompactThreshold")
    auto = usage.get("isAutoCompactEnabled") is True
    return {
        "type": "strata_context",
        "total_tokens": tokens,
        "raw_max_tokens": window,
        "auto_compact_threshold": threshold if auto and isinstance(threshold, int) else None,
    }


# Raw messages the SDK this was written against (0.2.180) drops as unknown,
# taken from the stream as they are (`SuggestingClient`).
RAW_TYPES = frozenset({"prompt_suggestion", "command_lifecycle"})


class SuggestingClient(ClaudeSDKClient):
    """A client that also yields `prompt_suggestion` and
    `command_lifecycle` messages.

    Claude Code sends a `prompt_suggestion` after a turn when started with
    `--prompt-suggestions` (`{"type": "prompt_suggestion", "suggestion":
    "..."}`), and a `command_lifecycle` as a prompt sent with a uuid is
    queued, started, completed or cancelled (`{"type": "command_lifecycle",
    "command_uuid", "state"}`). The SDK this was written against (0.2.180)
    has no types for them and drops them as unknown, so they are taken from
    the raw stream. A newer SDK that parses them is used as is.
    """

    async def receive_messages(self) -> AsyncIterator[Any]:
        query = getattr(self, "_query", None)
        if query is None:
            async for message in super().receive_messages():
                yield message
            return
        from claude_agent_sdk._internal.message_parser import parse_message

        async for data in query.receive_messages():
            message = parse_message(data)
            if message is not None:
                yield message
            elif isinstance(data, dict) and data.get("type") in RAW_TYPES:
                yield data


class ClaudeBackend:
    def __init__(self, cli_path: str | None = None, launcher: str | None = None):
        # None: the SDK looks for `claude` (its bundled one, then PATH).
        self._claude = cli_path
        # Runs `claude` in a scope of its own (strata_sidecar.scope).
        self._launcher = launcher

    @property
    def _cli_path(self) -> str | None:
        """What each Claude Code is started with: the launcher, while it is
        there (a switch that turns the limits off removes it)."""
        if self._launcher is not None and os.path.exists(self._launcher):
            return self._launcher
        return self._claude

    def _env(self, name: str) -> dict[str, str]:
        return claude_env(name, self._claude)

    def options(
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
        session_tool: SessionTool | None = None,
    ) -> ClaudeAgentOptions:
        extra: dict[str, str | None] = {
            # After each turn Claude Code predicts the next prompt (a
            # `prompt_suggestion` message; the user's `promptSuggestionEnabled`
            # setting still turns it off).
            "prompt-suggestions": None,
        }
        if mode == BYPASS:
            # Claude Code refuses bypass without it. Only a session the user
            # started in bypass gets it: any other could not be switched
            # into bypass without a restart.
            extra["allow-dangerously-skip-permissions"] = None
        # Design mode: the `strata` MCP server's tools, allowed outright,
        # and the guidance on them after Claude Code's own system prompt.
        # Without a way to reach strata-core, neither.
        servers: dict[str, Any] = {}
        allowed: list[str] = []
        prompt: dict[str, Any] = {"type": "preset", "preset": "claude_code"}
        # Every built-in tool, unless the session is an intake one.
        tools: list[str] | None = None
        disallowed: list[str] = []
        hooks: dict[str, Any] | None = None
        if intake_snapshot is not None:
            # Project intake: read-only, whatever the user's settings allow
            # (they are loaded all the same), and none of their MCP servers.
            # `tools` (`--tools`) is the built-in set; the `strata` server's
            # tools come from the in-process server, which is in the SDK's
            # own `--mcp-config` and so survives `--strict-mcp-config`.
            tools = list(intake.READ_ONLY)
            disallowed = list(intake.DISALLOWED)
            if intake_tool is not None:
                servers[intake.SERVER] = intake.server(intake_tool)
                allowed = list(intake.TOOLS)
                # Messages to the project's sessions: `SendMessage` waits
                # for the user's Send in the hook, never allowed outright.
                tools += intake.MESSAGING
                hooks = intake.hooks(intake_tool)
            else:
                disallowed += intake.MESSAGING
            prompt["append"] = intake.system_prompt(intake_snapshot)
        elif design_tool is not None:
            # Session proposals: beside the design tools, in the same
            # server, with their guidance after design mode's. Nothing else
            # changes: the user's MCP servers and tools stay.
            sdk_tools = design.tools(design_tool)
            allowed = list(design.TOOLS)
            append = design.GUIDANCE
            if session_tool is not None:
                sdk_tools += proposals.tools(session_tool)
                allowed += proposals.TOOLS
                append = f"{append}\n{proposals.GUIDANCE}"
            servers[design.SERVER] = create_sdk_mcp_server(design.SERVER, tools=sdk_tools)
            prompt["append"] = append
        return ClaudeAgentOptions(
            cwd=cwd,
            # A new session takes the id strata chose; a resumed one keeps
            # its own.
            session_id=None if resume else session,
            resume=session if resume else None,
            cli_path=self._cli_path,
            can_use_tool=can_use_tool(
                ask,
                session,
                cwd,
                designs=design_tool is not None,
                proposing=design_tool is not None and session_tool is not None and intake_snapshot is None,
            ),
            # None: what the user's settings say (`model`,
            # `permissions.defaultMode`).
            model=model,
            permission_mode=mode,  # type: ignore[arg-type]
            # The user's, the project's and local settings, as in a
            # terminal: CLAUDE.md, permission rules, hooks (strata-core
            # ignores its own hooks for hosted sessions).
            setting_sources=None,
            # Claude Code's own system prompt, as in a terminal (the SDK's
            # default is an empty one).
            system_prompt=prompt,  # type: ignore[arg-type]
            mcp_servers=servers,
            strict_mcp_config=intake_snapshot is not None,
            tools=tools,
            allowed_tools=allowed,
            disallowed_tools=disallowed,
            # strata's own (an intake session's gate on SendMessage); the
            # user's hooks come from their settings, beside these.
            hooks=hooks,  # type: ignore[arg-type]
            extra_args=extra,
            max_buffer_size=MAX_MESSAGE,
            env=self._env(session[:8]),
            stderr=lambda line: log.debug("claude %s: %s", session[:8], line.rstrip()),
        )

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
    ) -> ClaudeSession:
        # Until Claude Code reports its own (a mode from the user's settings).
        # A session for plan mode is in it from the start: nothing runs
        # before the switch.
        MODES.pop(session, None)
        if mode is not None:
            MODES[session] = mode
        first, then_plan = start_mode(mode, plan_exit)
        s = ClaudeSession(
            self.options(
                session, cwd, resume, ask, model, first, design_tool, intake_snapshot, intake_tool, session_tool
            ),
            then_plan=then_plan,
        )
        await s.start()
        return s

    async def title(self, session: str, cwd: str) -> str | None:
        # Claude Code's own title (or a rename's), if it wrote one.
        for wait in TITLE_LOOKS:
            await asyncio.sleep(wait)
            info = await asyncio.to_thread(get_session_info, session, cwd)
            if info is not None and info.custom_title:
                return info.custom_title
        messages = await asyncio.to_thread(get_session_messages, session, cwd, 20)
        exchange = titles.first_exchange(messages)
        if exchange is None:
            return None
        return await self.generate_title(cwd, *exchange)

    def title_options(self, cwd: str) -> ClaudeAgentOptions:
        """A one-shot call that only writes: a cheap model, no tools, none
        of the user's settings (so none of their hooks report it to
        strata-core as an agent), and no transcript left behind."""
        return ClaudeAgentOptions(
            cwd=cwd,
            cli_path=self._cli_path,
            model=TITLE_MODEL,
            system_prompt=titles.SYSTEM_PROMPT,
            tools=[],
            max_turns=1,
            setting_sources=[],
            extra_args={"no-session-persistence": None},
            max_buffer_size=MAX_MESSAGE,
            env=self._env("title"),
            stderr=lambda line: log.debug("claude title: %s", line.rstrip()),
        )

    async def generate_title(self, cwd: str, prompt: str, reply: str) -> str | None:
        answer: str | None = None
        async for message in query(
            prompt=titles.ask_for_title(prompt, reply), options=self.title_options(cwd)
        ):
            if isinstance(message, ResultMessage) and not message.is_error:
                answer = message.result
        return titles.tidy(answer)

    async def pull_request_text(
        self, session: str, cwd: str, facts: dict[str, Any]
    ) -> tuple[str, str] | None:
        messages = await asyncio.to_thread(get_session_messages, session, cwd)
        reply = pull_requests.last_reply(messages)
        options = ClaudeAgentOptions(
            cwd=cwd,
            cli_path=self._cli_path,
            model=PULL_REQUEST_MODEL,
            system_prompt=pull_requests.SYSTEM_PROMPT,
            tools=[],
            max_turns=1,
            setting_sources=[],
            extra_args={"no-session-persistence": None},
            max_buffer_size=MAX_MESSAGE,
            env=self._env("pr"),
            stderr=lambda line: log.debug("claude pull request: %s", line.rstrip()),
        )
        answer: str | None = None
        async for message in query(
            prompt=pull_requests.ask_for_text(facts, reply), options=options
        ):
            if isinstance(message, ResultMessage) and not message.is_error:
                answer = message.result
        return pull_requests.split(answer)

    async def store_title(self, session: str, cwd: str, title: str) -> bool:
        try:
            await asyncio.to_thread(rename_session, session, title, cwd)
        except FileNotFoundError:
            return False
        return True


def claude_env(name: str, claude: str | None = None) -> dict[str, str]:
    """What a Claude Code is started with besides the sidecar's own
    environment. `name` names the scope the agent launcher puts it in
    (strata_sidecar.scope): the session's id, or what the one-shot run is
    for; `claude` is the Claude Code the launcher runs."""
    env = {
        "CLAUDE_AGENT_SDK_CLIENT_APP": f"strata-sidecar/{__version__}",
        scope.AGENT: scope.unit_name(name),
    }
    if claude is not None:
        env[scope.CLAUDE] = claude
    return env


# Claude Code's exit code when it was SIGKILLed: -9 from the SDK, which
# waits on it directly, 137 through a shell.
KILLED = (-9, 137)


def read_error(err: Exception) -> str:
    """Why reading Claude Code's output stopped, as the user is told it."""
    if isinstance(err, ProcessError) and err.exit_code in KILLED:
        return (
            "Claude Code was killed (SIGKILL), most likely for going over this "
            "agent's memory limit (programs.strata.agents.host.memory). "
            "Resume the session to continue."
        )
    if isinstance(err, CLIJSONDecodeError) and "maximum buffer size" in err.line:
        log.warning("message over the limit: %s", err.original_error)
        return (
            f"Claude Code sent a message larger than {MAX_MESSAGE // (1024 * 1024)} MiB, "
            "more than strata reads, so the session stopped."
        )
    return str(err) or repr(err)


class ClaudeSession:
    def __init__(self, options: ClaudeAgentOptions, then_plan: bool = False):
        self._options = options
        # Switched to plan mode once connected (`start_mode`).
        self._then_plan = then_plan
        # The session's id: the one it was given, or the one it resumes.
        self.session: str = str(options.resume or options.session_id or "")
        self._commands: asyncio.Queue[tuple[str, Any, asyncio.Future[Any] | None]] = (
            asyncio.Queue()
        )
        self._messages: asyncio.Queue[dict[str, Any] | None] = asyncio.Queue()
        self._ready: asyncio.Future[None] | None = None
        self._owner: asyncio.Task[None] | None = None
        self._error: str | None = None
        # The session's slash commands (not `_commands`, the owner's queue).
        self._slash_commands: list[dict[str, str]] = []
        # The context ask under way, and whether another is wanted after it.
        self._context: asyncio.Task[None] | None = None
        self._context_again = False

    @property
    def error(self) -> str | None:
        return self._error

    @property
    def commands(self) -> list[dict[str, str]]:
        return self._slash_commands

    async def start(self) -> None:
        self._ready = asyncio.get_running_loop().create_future()
        self._owner = asyncio.create_task(self._run())
        await self._ready

    async def send(
        self, prompt: str, uuid: str | None = None, content: list[dict[str, Any]] | None = None
    ) -> None:
        await self._command("send", (prompt, uuid, content))

    async def cancel(self, uuid: str) -> bool:
        return bool(await self._command("cancel", uuid))

    async def deliver(self, hold_id: str | None) -> str:
        return str(await self._command("deliver", hold_id))

    async def interrupt(self) -> None:
        await self._command("interrupt")

    async def rename(self, title: str) -> bool:
        return bool(await self._command("rename", title))

    async def set_model(self, model: str | None) -> None:
        await self._command("model", model)

    async def set_mode(self, mode: str) -> bool:
        if mode == BYPASS and not self.bypass_allowed:
            return False
        await self._command("mode", mode)
        return True

    @property
    def bypass_allowed(self) -> bool:
        """Started allowing bypass (`options`)."""
        extra = getattr(self._options, "extra_args", None) or {}
        return "allow-dangerously-skip-permissions" in extra

    async def close(self) -> None:
        if self._owner is None or self._owner.done():
            return
        await self._command("close")

    async def messages(self) -> AsyncIterator[dict[str, Any]]:
        while (message := await self._messages.get()) is not None:
            yield message

    async def _command(self, name: str, arg: Any = None) -> Any:
        if self._owner is None or self._owner.done():
            raise RuntimeError("the session has ended")
        done: asyncio.Future[Any] = asyncio.get_running_loop().create_future()
        await self._commands.put((name, arg, done))
        return await done

    async def _run(self) -> None:
        assert self._ready is not None
        client = SuggestingClient(options=self._options)
        try:
            await client.connect()
        except BaseException as err:
            self._ready.set_exception(err)
            return
        if self._then_plan:
            # Before it is open, so before any prompt: a session that should
            # plan never runs a turn in another mode.
            try:
                await client.set_permission_mode(PLAN_MODE)
            except BaseException as err:
                self._ready.set_exception(err)
                try:
                    await asyncio.wait_for(client.disconnect(), CLOSE_TIMEOUT)
                except Exception as close_err:
                    log.warning("closing a session: %s", close_err)
                return
        # The slash commands and their descriptions, from the initialize
        # response it already has.
        try:
            self._slash_commands = described(await client.get_server_info())
        except Exception as err:
            log.debug("no server info: %s", err)
        self._ready.set_result(None)
        reader = asyncio.create_task(self._read(client))
        closing: asyncio.Future[Any] | None = None
        try:
            while True:
                name, arg, done = await self._commands.get()
                if name == "ended":
                    break
                if name == "close":
                    closing = done
                    break
                try:
                    result: Any = None
                    if name == "send":
                        prompt, uuid, content = arg
                        if content is not None:
                            await client.query(user_message(content, uuid))
                        elif uuid is None:
                            await client.query(prompt)
                        else:
                            await client.query(user_message(prompt, uuid))
                    elif name == "cancel":
                        result = await cancel_queued(client, arg)
                    elif name == "deliver":
                        result = await deliver_held(client, arg)
                    elif name == "interrupt":
                        await client.interrupt()
                    elif name == "rename":
                        result = await rename_running(client, self.session, arg)
                    elif name == "model":
                        await client.set_model(arg)
                    elif name == "mode":
                        await client.set_permission_mode(arg)
                        MODES[self.session] = arg
                    if done is not None:
                        done.set_result(result)
                except Exception as err:
                    if done is not None:
                        done.set_exception(err)
        except Exception as err:
            # A bug here must not end the session silently: say why.
            log.exception("session %s failed", self.session[:8])
            self._error = self._error or f"strata-sidecar: {err!r}"
        finally:
            try:
                await asyncio.wait_for(client.disconnect(), CLOSE_TIMEOUT)
            except Exception as err:
                log.warning("closing a session: %s", err)
            reader.cancel()
            await asyncio.gather(reader, return_exceptions=True)
            if self._context is not None:
                self._context.cancel()
                await asyncio.gather(self._context, return_exceptions=True)
            await self._messages.put(None)
            # Commands that arrived too late.
            while not self._commands.empty():
                _, _, done = self._commands.get_nowait()
                if done is not None and not done.done():
                    done.set_exception(RuntimeError("the session has ended"))
            if closing is not None and not closing.done():
                closing.set_result(None)

    def _want_context(self, client: ClaudeSDKClient) -> None:
        """Asks Claude Code how full the context is, beside the owner's
        queue, so a stop or a prompt never waits on the answer. One ask at
        a time; one wanted meanwhile follows it."""
        if self._context is not None and not self._context.done():
            self._context_again = True
            return
        self._context_again = False
        self._context = asyncio.create_task(self._ask_context(client))

    async def _ask_context(self, client: ClaudeSDKClient) -> None:
        while True:
            try:
                usage = await asyncio.wait_for(client.get_context_usage(), CONTEXT_TIMEOUT)
            except Exception as err:
                log.debug("session %s: no context usage: %s", self.session[:8], err)
            else:
                if (message := context_message(usage)) is not None:
                    await self._messages.put(message)
            if not self._context_again:
                return
            self._context_again = False

    async def _read(self, client: ClaudeSDKClient) -> None:
        try:
            async for message in client.receive_messages():
                if (mode := reported_mode(message)) is not None:
                    MODES[self.session] = mode
                wire = to_wire(message)
                await self._messages.put(wire)
                # How full the context is now, sent on after this message.
                if wants_context(wire):
                    self._want_context(client)
            self._error = self._error or "Claude Code exited"
        except asyncio.CancelledError:
            raise
        except Exception as err:
            self._error = read_error(err)
        # Claude Code is gone: let the owner shut the client down.
        self._commands.put_nowait(("ended", None, None))
