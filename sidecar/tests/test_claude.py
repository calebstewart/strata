"""The SDK backend's options and permission callback, built without
connecting: nothing here starts Claude Code."""

from __future__ import annotations

import json
import os
import tempfile
import unittest
import warnings
from pathlib import Path
from types import SimpleNamespace
from typing import Any

from claude_agent_sdk import (
    CanUseToolShadowedWarning,
    CLIJSONDecodeError,
    PermissionResultAllow,
    ProcessError,
    PermissionResultDeny,
    SystemMessage,
    ToolPermissionContext,
)
from claude_agent_sdk.types import _get_can_use_tool_shadowed_warning

from claude_agent_sdk._internal.transport.subprocess_cli import SubprocessCLITransport

from strata_sidecar import claude, design, intake, proposals
from strata_sidecar.claude import (
    MAX_MESSAGE,
    MAX_REQUEST_INPUT,
    ClaudeBackend,
    fit_request,
    permission_result,
    read_error,
)
from strata_sidecar.wire import MAX_STRING


class Asked:
    """A stand-in for the host's `ask`: records the question, gives a set
    answer."""

    def __init__(self, answer: dict[str, Any]):
        self.answer = answer
        self.calls: list[tuple[str, dict[str, Any], dict[str, Any]]] = []

    async def __call__(self, tool: str, input: dict[str, Any], context: dict[str, Any]):
        self.calls.append((tool, input, context))
        return self.answer


class OptionsTest(unittest.IsolatedAsyncioTestCase):
    def test_new_and_resumed_sessions(self) -> None:
        backend = ClaudeBackend("/nix/store/x-claude-code/bin/claude")
        ask = Asked({"decision": "deny"})
        new = backend.options("s1", "/src/x", resume=False, ask=ask)
        self.assertEqual((new.session_id, new.resume), ("s1", None))
        self.assertEqual(str(new.cwd), "/src/x")
        self.assertEqual(str(new.cli_path), "/nix/store/x-claude-code/bin/claude")
        # The user's own settings and login, as in a terminal; no API key or
        # config directory of strata's.
        self.assertIsNone(new.setting_sources)
        self.assertNotIn("ANTHROPIC_API_KEY", new.env)
        self.assertNotIn("CLAUDE_CONFIG_DIR", new.env)
        # Claude Code predicts the next prompt after each turn.
        self.assertEqual(new.extra_args, {"prompt-suggestions": None})
        resumed = backend.options("s1", "/src/x", resume=True, ask=ask)
        self.assertEqual((resumed.session_id, resumed.resume), (None, "s1"))
        self.assertIsNone(ClaudeBackend().options("s", "/", False, ask).cli_path)
        # Without a model or mode, Claude Code's settings decide.
        self.assertEqual((new.model, new.permission_mode), (None, None))

    def test_the_model_and_mode_it_starts_with(self) -> None:
        ask = Asked({"decision": "deny"})
        options = ClaudeBackend().options("s1", "/src/x", False, ask, model="opus[1m]", mode="plan")
        self.assertEqual((options.model, options.permission_mode), ("opus[1m]", "plan"))
        self.assertNotIn("allow-dangerously-skip-permissions", options.extra_args)
        # Claude Code takes bypass only from a session started allowing it,
        # and only a session that starts in bypass is.
        bypass = ClaudeBackend().options("s1", "/src/x", False, ask, mode="bypassPermissions")
        self.assertIn("allow-dangerously-skip-permissions", bypass.extra_args)

    def test_plan_mode_starts_where_it_leads(self) -> None:
        # Started in plan, Claude Code would leave it for `default`: a
        # session for plan starts in the mode it leads to and switches.
        self.assertEqual(claude.start_mode("plan", "auto"), ("auto", True))
        self.assertEqual(claude.start_mode("plan", "acceptEdits"), ("acceptEdits", True))
        # None, plan itself, or bypass (never): the user's settings.
        for exit in [None, "plan", "bypassPermissions"]:
            self.assertEqual(claude.start_mode("plan", exit), (None, True), exit)
        # Any other mode starts as it is.
        self.assertEqual(claude.start_mode("default", "auto"), ("default", False))
        self.assertEqual(claude.start_mode(None, "auto"), (None, False))
        self.assertEqual(claude.start_mode("bypassPermissions", None), ("bypassPermissions", False))

    def test_design_mode(self) -> None:
        async def design_tool(action: str, path: str | None) -> Any:
            return None

        ask = Asked({"decision": "deny"})
        options = ClaudeBackend().options("s1", "/src/x", False, ask, design_tool=design_tool)
        # The `strata` server, in-process, with both tools allowed outright.
        self.assertEqual(list(options.mcp_servers), ["strata"])  # type: ignore[arg-type]
        self.assertEqual(options.mcp_servers["strata"]["type"], "sdk")  # type: ignore[index]
        self.assertEqual(options.allowed_tools, ["mcp__strata__design_open", "mcp__strata__design_close"])
        # Claude Code's own system prompt, the guidance after it.
        self.assertEqual(options.system_prompt["type"], "preset")  # type: ignore[index]
        self.assertEqual(options.system_prompt["preset"], "claude_code")  # type: ignore[index]
        self.assertEqual(options.system_prompt["append"], design.GUIDANCE)  # type: ignore[index]
        # Every other tool still asks; the SDK's warning that these two do
        # not is expected, and silenced.
        message = _get_can_use_tool_shadowed_warning(None, options.allowed_tools)
        assert message is not None
        self.assertTrue(
            any(
                action == "ignore"
                and category is CanUseToolShadowedWarning
                and regex is not None
                and regex.match(message)
                for action, regex, category, _, _ in warnings.filters
            )
        )
        other = _get_can_use_tool_shadowed_warning(None, [*options.allowed_tools, "Bash"])
        assert other is not None
        self.assertFalse(
            any(
                action == "ignore" and category is CanUseToolShadowedWarning and regex is not None and regex.match(other)
                for action, regex, category, _, _ in warnings.filters
            )
        )
        # With the proposal tools too: one server, both sets allowed, both
        # guidances; nothing else about the session changes.
        async def session_tool(action: str, args: dict[str, Any]) -> Any:
            return None

        both = ClaudeBackend().options(
            "s1", "/src/x", False, ask, design_tool=design_tool, session_tool=session_tool
        )
        self.assertEqual(list(both.mcp_servers), ["strata"])  # type: ignore[arg-type]
        self.assertEqual(both.allowed_tools, [*design.TOOLS, *proposals.TOOLS])
        self.assertEqual(
            both.system_prompt["append"], f"{design.GUIDANCE}\n{proposals.GUIDANCE}"  # type: ignore[index]
        )
        self.assertEqual((both.tools, both.disallowed_tools, both.strict_mcp_config), (None, [], False))
        self.assertIsNone(both.setting_sources)
        message = _get_can_use_tool_shadowed_warning(None, both.allowed_tools)
        assert message is not None
        self.assertTrue(
            any(
                action == "ignore"
                and category is CanUseToolShadowedWarning
                and regex is not None
                and regex.match(message)
                for action, regex, category, _, _ in warnings.filters
            )
        )
        # Without a way to reach strata-core, no tools and no guidance.
        bare = ClaudeBackend().options("s1", "/src/x", False, ask)
        self.assertEqual((bare.mcp_servers, bare.allowed_tools), ({}, []))
        self.assertEqual(bare.system_prompt, {"type": "preset", "preset": "claude_code"})

    def test_an_intake_session_is_read_only(self) -> None:
        async def design_tool(action: str, path: str | None) -> Any:
            return None

        async def intake_tool(action: str, args: dict[str, Any]) -> Any:
            return None

        ask = Asked({"decision": "deny"})
        snapshot = '<strata-snapshot project="strata">\nOpen sessions: none.\n</strata-snapshot>'
        options = ClaudeBackend("/bin/claude").options(
            "s1",
            "/src/x",
            False,
            ask,
            model="sonnet",
            design_tool=design_tool,
            intake_snapshot=snapshot,
            intake_tool=intake_tool,
            session_tool=intake_tool,
        )
        # Read-only tools are its whole tool set, the write tools denied on
        # top, and none of the user's MCP servers: their settings are still
        # loaded, and may allow Bash or Edit, so permission rules cannot be
        # what keeps it read-only.
        self.assertIsNone(options.setting_sources)
        # And Claude Code's messaging tools, SendMessage behind strata's
        # hook (never allowed outright).
        self.assertEqual(options.tools, ["Read", "Grep", "Glob", "ListAgents", "SendMessage"])
        self.assertNotIn("SendMessage", options.allowed_tools)
        assert options.hooks is not None
        (matcher,) = options.hooks["PreToolUse"]
        self.assertEqual((matcher.matcher, matcher.on_failure), ("SendMessage", "block"))
        for tool in ("Bash", "Edit", "MultiEdit", "Write", "NotebookEdit"):
            self.assertNotIn(tool, options.tools)  # type: ignore[operator]
            self.assertIn(tool, options.disallowed_tools)
        self.assertTrue(options.strict_mcp_config)
        # No design tools (it has no worktree): the `strata` server has the
        # intake tools, allowed outright, and only those.
        self.assertEqual(list(options.mcp_servers), ["strata"])  # type: ignore[arg-type]
        self.assertEqual(options.mcp_servers["strata"]["type"], "sdk")  # type: ignore[index]
        self.assertEqual(
            options.allowed_tools,
            [
                "mcp__strata__refresh_snapshot",
                "mcp__strata__get_brief",
                "mcp__strata__get_diff_stat",
                "mcp__strata__search_history",
                "mcp__strata__github_search",
                "mcp__strata__github_get",
                # Allowed outright: the card the user approves is the gate.
                "mcp__strata__github_create_issue",
                "mcp__strata__github_update_issue",
                "mcp__strata__github_close_duplicate",
                "mcp__strata__propose_session",
                "mcp__strata__park_idea",
            ],
        )
        self.assertFalse(set(options.allowed_tools) & set(options.disallowed_tools))
        # The SDK's warning that they skip the permission callback is
        # expected, and silenced.
        message = _get_can_use_tool_shadowed_warning(None, options.allowed_tools)
        assert message is not None
        self.assertTrue(
            any(
                action == "ignore"
                and category is CanUseToolShadowedWarning
                and regex is not None
                and regex.match(message)
                for action, regex, category, _, _ in warnings.filters
            )
        )
        self.assertEqual(options.model, "sonnet")
        # Claude Code's own system prompt, then the guidance and the snapshot.
        self.assertEqual(options.system_prompt["preset"], "claude_code")  # type: ignore[index]
        append = options.system_prompt["append"]  # type: ignore[index]
        self.assertTrue(append.startswith(intake.GUIDANCE))
        self.assertTrue(append.rstrip().endswith(snapshot))
        # As Claude Code is started.
        command = SubprocessCLITransport("", options)._build_command()
        self.assertEqual(command[command.index("--tools") + 1], "Read,Grep,Glob,ListAgents,SendMessage")
        self.assertIn("Bash", command[command.index("--disallowedTools") + 1].split(","))
        # Under --strict-mcp-config the in-process server is still there:
        # it is in the SDK's own --mcp-config.
        self.assertIn("--strict-mcp-config", command)
        mcp = json.loads(command[command.index("--mcp-config") + 1])
        self.assertEqual(list(mcp["mcpServers"]), ["strata"])
        self.assertEqual(mcp["mcpServers"]["strata"]["type"], "sdk")
        self.assertEqual(command[command.index("--allowedTools") + 1].split(","), intake.TOOLS)
        # Without a way to reach strata-core, no server and nothing allowed.
        bare = ClaudeBackend().options("s1", "/src/x", False, ask, intake_snapshot=snapshot)
        self.assertEqual((bare.mcp_servers, bare.allowed_tools), ({}, []))
        # Nor any messaging: no hook could ask the user.
        self.assertEqual(bare.tools, ["Read", "Grep", "Glob"])
        self.assertIn("SendMessage", bare.disallowed_tools)
        self.assertIsNone(bare.hooks)

        # Other sessions keep every tool and the user's MCP servers.
        other = ClaudeBackend().options("s1", "/src/x", False, ask)
        self.assertEqual((other.tools, other.disallowed_tools, other.strict_mcp_config), (None, [], False))

    def test_large_messages_are_read(self) -> None:
        async def design_tool(action: str, path: str | None) -> Any:
            return None

        async def intake_tool(name: str, args: dict[str, Any]) -> Any:
            return None

        ask = Asked({"decision": "deny"})
        backend = ClaudeBackend()
        every = {
            "plain": backend.options("s1", "/src/x", False, ask),
            "design": backend.options("s1", "/src/x", False, ask, design_tool=design_tool),
            "intake": backend.options(
                "s1", "/src/x", False, ask, intake_snapshot="{}", intake_tool=intake_tool
            ),
            "title": backend.title_options("/src/x"),
        }
        # Well over the SDK's 1 MiB default (a tool result with a screenshot
        # passes that), and what the transport actually reads up to.
        self.assertGreaterEqual(MAX_MESSAGE, 16 * 1024 * 1024)
        for kind, options in every.items():
            with self.subTest(kind):
                self.assertEqual(options.max_buffer_size, MAX_MESSAGE)
                self.assertEqual(SubprocessCLITransport("", options)._max_buffer_size, MAX_MESSAGE)

    def test_a_message_over_the_limit_is_explained(self) -> None:
        # As the SDK's transport raises it.
        over = CLIJSONDecodeError(
            f"JSON message exceeded maximum buffer size of {MAX_MESSAGE} bytes",
            ValueError(f"Buffer size {MAX_MESSAGE + 1} exceeds limit {MAX_MESSAGE}"),
        )
        self.assertEqual(
            read_error(over),
            "Claude Code sent a message larger than 64 MiB, more than strata reads, so the session stopped.",
        )
        # Anything else is passed on as it is.
        bad = CLIJSONDecodeError("{not json", ValueError("x"))
        self.assertEqual(read_error(bad), str(bad))
        self.assertEqual(read_error(RuntimeError()), "RuntimeError()")

    def test_a_killed_claude_is_explained(self) -> None:
        # SIGKILL: what an OOM kill in the agent's scope looks like.
        for code in (-9, 137):
            with self.subTest(code):
                message = read_error(ProcessError("Command failed", exit_code=code))
                self.assertIn("killed (SIGKILL)", message)
                self.assertIn("programs.strata.agents.host.memory", message)
        # Any other exit is passed on as it is.
        failed = ProcessError("Command failed", exit_code=1)
        self.assertEqual(read_error(failed), str(failed))

    def test_each_claude_names_its_scope(self) -> None:
        # The agent launcher names each scope after STRATA_AGENT
        # (strata_sidecar.scope, nix/hm/agents.nix).
        ask = Asked({"decision": "deny"})
        backend = ClaudeBackend("/bin/claude")
        session = backend.options("f1de1d60-df9d-417d", "/src/x", False, ask)
        self.assertEqual(session.env["STRATA_AGENT"], "f1de1d60")
        self.assertEqual(backend.title_options("/src/x").env["STRATA_AGENT"], "title")
        for options in (session, backend.title_options("/src/x")):
            self.assertTrue(options.env["CLAUDE_AGENT_SDK_CLIENT_APP"].startswith("strata-sidecar/"))
        # Without a launcher, claude runs itself.
        self.assertEqual(str(session.cli_path), "/bin/claude")

    def test_the_launcher_runs_claude_while_it_is_there(self) -> None:
        ask = Asked({"decision": "deny"})
        with tempfile.TemporaryDirectory() as d:
            launcher = Path(d) / "agent-launcher"
            launcher.write_text("#!/bin/sh\n")
            backend = ClaudeBackend("/bin/claude", str(launcher))
            options = backend.options("s1", "/src/x", False, ask)
            self.assertEqual(str(options.cli_path), str(launcher))
            self.assertEqual(options.env["STRATA_AGENT_CLAUDE"], "/bin/claude")
            # A switch that turns the limits off removes it.
            launcher.unlink()
            self.assertEqual(str(backend.options("s1", "/src/x", False, ask).cli_path), "/bin/claude")

    async def test_the_callback_asks_and_waits(self) -> None:
        ask = Asked({"decision": "deny", "message": "use trash"})
        options = ClaudeBackend().options("s1", "/src/x", resume=False, ask=ask)
        assert options.can_use_tool is not None
        context = ToolPermissionContext(tool_use_id="toolu_1", title="Claude wants to run rm", agent_id=None)
        answer = await options.can_use_tool("Bash", {"command": "rm -r x" + "y" * 5000}, context)
        self.assertIsInstance(answer, PermissionResultDeny)
        assert isinstance(answer, PermissionResultDeny)
        self.assertEqual(answer.message, "use trash")
        ((tool, input, ctx),) = ask.calls
        self.assertEqual(tool, "Bash")
        # strata-core gets the input cut short, says so, and the context it
        # shows.
        self.assertLess(len(input["command"]), 4200)
        self.assertEqual(ctx, {"toolUseId": "toolu_1", "title": "Claude wants to run rm", "truncated": True})
        # An input shown whole is not flagged.
        await options.can_use_tool("Bash", {"command": "ls"}, context)
        self.assertEqual(ask.calls[1][1:], ({"command": "ls"}, {"toolUseId": "toolu_1", "title": "Claude wants to run rm"}))


class ResultTest(unittest.TestCase):
    def test_allow_and_deny(self) -> None:
        allowed = permission_result({"command": "ls"}, {"decision": "allow"})
        self.assertIsInstance(allowed, PermissionResultAllow)
        assert isinstance(allowed, PermissionResultAllow)
        # The input as Claude Code sent it, unchanged.
        self.assertIsNone(allowed.updated_input)
        denied = permission_result({}, {"decision": "deny", "interrupt": True})
        assert isinstance(denied, PermissionResultDeny)
        self.assertTrue(denied.interrupt)
        self.assertTrue(denied.message)
        # Anything but allow is a denial.
        self.assertIsInstance(permission_result({}, {}), PermissionResultDeny)

    def test_a_plan_goes_whole_when_it_fits(self) -> None:
        plan = "# Plan\n" + "step\n" * MAX_STRING
        self.assertEqual(fit_request("ExitPlanMode", {"plan": plan}), ({"plan": plan}, False))
        # Any other tool's long string is cut, as before.
        shown, cut = fit_request("Bash", {"command": plan})
        self.assertTrue(cut)
        self.assertLessEqual(len(shown["command"]), MAX_STRING + 1)
        # A plan past the request's bound is cut like anything else.
        huge = "x" * (MAX_REQUEST_INPUT + 1)
        shown, cut = fit_request("ExitPlanMode", {"plan": huge})
        self.assertTrue(cut)
        self.assertLess(len(shown["plan"]), len(huge))

    def test_questions_get_their_answers(self) -> None:
        input = {"questions": [{"question": "Which DB?", "options": []}, {"question": "Why?"}]}
        result = permission_result(input, {"decision": "allow", "answers": ["sqlite", "small"]})
        assert isinstance(result, PermissionResultAllow)
        self.assertEqual(
            result.updated_input,
            {**input, "answers": {"Which DB?": "sqlite", "Why?": "small"}},
        )


if __name__ == "__main__":
    unittest.main()


class SuggestionsTest(unittest.IsolatedAsyncioTestCase):
    async def test_the_raw_suggestion_is_not_dropped(self) -> None:
        from strata_sidecar.claude import SuggestingClient
        from strata_sidecar.wire import to_wire

        stream = [
            {"type": "system", "subtype": "init", "session_id": "s1", "data": {}},
            {"type": "prompt_suggestion", "suggestion": "run the tests", "uuid": "u", "session_id": "s1"},
            {"type": "command_lifecycle", "command_uuid": "c1", "state": "queued", "uuid": "u2"},
            {"type": "something_new", "x": 1},
        ]

        class Query:
            async def receive_messages(self):
                for data in stream:
                    yield data

        client = SuggestingClient()
        client._query = Query()  # type: ignore[assignment]
        seen = [to_wire(m) async for m in client.receive_messages()]
        self.assertEqual([m["type"] for m in seen], ["system", "prompt_suggestion", "command_lifecycle"])
        self.assertEqual(seen[1]["suggestion"], "run the tests")
        self.assertEqual((seen[2]["command_uuid"], seen[2]["state"]), ("c1", "queued"))

    async def test_a_queued_prompt_is_cancelled_through_the_control_channel(self) -> None:
        from strata_sidecar.claude import cancel_queued

        sent: list = []

        def client(answer):
            async def send(request, timeout):
                sent.append(request)
                if isinstance(answer, Exception):
                    raise answer
                return answer

            return SimpleNamespace(_query=SimpleNamespace(_send_control_request=send))

        self.assertTrue(await cancel_queued(client({"cancelled": True, "message_uuid": "u1"}), "u1"))
        self.assertEqual(sent, [{"subtype": "cancel_async_message", "message_uuid": "u1"}])
        self.assertFalse(await cancel_queued(client({"cancelled": False}), "u1"))
        self.assertFalse(await cancel_queued(client(RuntimeError("unknown subtype")), "u1"))
        self.assertFalse(await cancel_queued(SimpleNamespace(), "u1"))

    async def test_a_held_message_is_delivered_through_the_control_channel(self) -> None:
        from strata_sidecar.claude import deliver_held

        sent: list = []

        def client(answer):
            async def send(request, timeout):
                sent.append(request)
                return answer

            return SimpleNamespace(_query=SimpleNamespace(_send_control_request=send))

        # With its handle: the person's answer to that hold, as Claude Code
        # 2.1.353 takes it.
        outcome = await deliver_held(client({"outcome": "waiting", "always_deliver": {}}), "h1")
        self.assertEqual(outcome, "waiting")
        self.assertEqual(sent, [{"subtype": "decide_held_peer_message", "hold_id": "h1", "decision": "deliver"}])
        # Without one: let messages in for a moment, then the user's setting.
        sent.clear()
        self.assertEqual(await deliver_held(client({}), None), "delivered")
        self.assertEqual(
            [r["settings"]["crossSessionInbound"] for r in sent],
            ["accept", None],
        )
        with self.assertRaises(RuntimeError):
            await deliver_held(SimpleNamespace(), "h1")


async def _no_design(action: str, path: str | None) -> Any:
    return None


class DesignModeTest(unittest.IsolatedAsyncioTestCase):
    """Design mode runs in plan mode: what the permission callback does
    with a design's writes and a plan without its text."""

    def setUp(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.tree = Path(self.dir.name) / "tree"
        (self.tree / ".strata/design").mkdir(parents=True)
        self.context = ToolPermissionContext(tool_use_id="toolu_1", agent_id=None)

    def tearDown(self) -> None:
        self.dir.cleanup()

    def callback(self, ask: Asked, designs: bool = True, mode: str | None = "plan") -> Any:
        claude.MODES.pop("s1", None)
        if mode is not None:
            claude.MODES["s1"] = mode
        self.addCleanup(claude.MODES.pop, "s1", None)
        options = ClaudeBackend().options(
            "s1", str(self.tree), resume=False, ask=ask, design_tool=_no_design if designs else None
        )
        assert options.can_use_tool is not None
        return options.can_use_tool

    async def test_a_designs_writes_ask_nobody(self) -> None:
        ask = Asked({"decision": "deny"})
        allow = self.callback(ask)
        for tool, input in [
            ("Write", {"file_path": str(self.tree / ".strata/design/x.html"), "content": "<p>"}),
            ("Edit", {"file_path": ".strata/design/x.html", "old_string": "a", "new_string": "b"}),
            ("MultiEdit", {"file_path": ".strata/design/sub/y.html", "edits": []}),
        ]:
            self.assertIsInstance(await allow(tool, input, self.context), PermissionResultAllow, input)
        self.assertEqual(ask.calls, [])
        # Anything else asks: out of the directory, through a symlink out
        # of it, the directory itself, another tool, or design mode off.
        outside = Path(self.dir.name) / "outside"
        outside.mkdir()
        (self.tree / ".strata/design/out").symlink_to(outside)
        for tool, input in [
            ("Write", {"file_path": "src/main.rs"}),
            ("Write", {"file_path": ".strata/design/../../x.html"}),
            ("Write", {"file_path": ".strata/design/out/x.html"}),
            ("Write", {"file_path": ".strata/design"}),
            ("Bash", {"command": "echo > .strata/design/x.html"}),
            ("NotebookEdit", {"notebook_path": ".strata/design/x.ipynb"}),
        ]:
            self.assertIsInstance(await allow(tool, input, self.context), PermissionResultDeny, input)
        off = self.callback(ask, designs=False)
        await off("Write", {"file_path": ".strata/design/x.html"}, self.context)
        # Out of plan mode, a design's write asks as any other does.
        default = self.callback(ask, mode="default")
        await default("Write", {"file_path": ".strata/design/x.html"}, self.context)
        self.assertEqual(len(ask.calls), 8)

    async def test_the_design_tools_ask_nobody_in_plan_mode(self) -> None:
        # Plan mode sends even allowed MCP tools to the callback.
        ask = Asked({"decision": "deny"})
        allow = self.callback(ask)
        for tool, input in [(design.OPEN, {"path": ".strata/design/x.html"}), (design.CLOSE, {})]:
            self.assertIsInstance(await allow(tool, input, self.context), PermissionResultAllow, tool)
        self.assertEqual(ask.calls, [])
        # Another MCP tool still asks; and with design mode off, or out of
        # plan mode, the design tools ask as any other would.
        await allow("mcp__strata__other", {}, self.context)
        await self.callback(ask, designs=False)(design.OPEN, {"path": "x.html"}, self.context)
        await self.callback(ask, mode="default")(design.CLOSE, {}, self.context)
        await self.callback(ask, mode=None)(design.OPEN, {"path": "x.html"}, self.context)
        self.assertEqual(len(ask.calls), 4)

    async def test_the_proposal_tools_ask_nobody_in_plan_mode(self) -> None:
        ask = Asked({"decision": "deny"})

        async def session_tool(action: str, args: dict[str, Any]) -> Any:
            return None

        def callback(mode: str | None, proposing: bool = True) -> Any:
            claude.MODES.pop("s1", None)
            if mode is not None:
                claude.MODES["s1"] = mode
            options = ClaudeBackend().options(
                "s1",
                str(self.tree),
                resume=False,
                ask=ask,
                design_tool=_no_design,
                session_tool=session_tool if proposing else None,
            )
            assert options.can_use_tool is not None
            return options.can_use_tool

        self.addCleanup(claude.MODES.pop, "s1", None)
        allow = callback("plan")
        for tool in proposals.TOOLS:
            self.assertIsInstance(await allow(tool, {}, self.context), PermissionResultAllow, tool)
        self.assertEqual(ask.calls, [])
        # Without them, or out of plan mode (where `allowed_tools` covers
        # them), the callback asks as for any tool.
        await callback("plan", proposing=False)(proposals.PROPOSE, {}, self.context)
        await callback("default")(proposals.PROPOSE, {}, self.context)
        self.assertEqual(len(ask.calls), 2)

    async def test_a_symlinked_design_directory_is_not_a_design(self) -> None:
        ask = Asked({"decision": "deny"})
        outside = Path(self.dir.name) / "outside"
        outside.mkdir()
        (self.tree / ".strata/design").rmdir()
        (self.tree / ".strata/design").symlink_to(outside)
        allow = self.callback(ask)
        deny = await allow("Write", {"file_path": ".strata/design/x.html"}, self.context)
        self.assertIsInstance(deny, PermissionResultDeny)
        self.assertEqual(len(ask.calls), 1)

    def test_the_mode_is_what_claude_code_reports(self) -> None:
        self.assertEqual(claude.reported_mode(SystemMessage("status", {"permissionMode": "plan"})), "plan")
        self.assertEqual(claude.reported_mode(SystemMessage("init", {"permissionMode": "default"})), "default")
        self.assertIsNone(claude.reported_mode(SystemMessage("status", {"status": "compacting"})))
        self.assertIsNone(claude.reported_mode({"permissionMode": "plan"}))

    async def test_a_plan_without_its_text_gets_the_plan_file(self) -> None:
        config = Path(self.dir.name) / "config"
        (config / "plans").mkdir(parents=True)
        (config / "plans/design-a-pane.md").write_text("# Pane\n\n1. Draw it\n")
        transcript = "\n".join(
            json.dumps(e)
            for e in [
                {"type": "user", "slug": "design-a-pane", "message": {"content": '{"slug": "../etc"}'}},
                {"type": "assistant", "message": {"content": "x"}},
            ]
        )
        read = claude.sessions._read_session_file
        claude.sessions._read_session_file = lambda session, cwd: transcript  # type: ignore[assignment]
        os.environ["CLAUDE_CONFIG_DIR"] = str(config)
        try:
            ask = Asked({"decision": "allow"})
            await self.callback(ask)("ExitPlanMode", {}, self.context)
            self.assertEqual(ask.calls[0][1], {"plan": "# Pane\n\n1. Draw it\n"})
            # One that carries its plan keeps it.
            await self.callback(ask)("ExitPlanMode", {"plan": "# Own"}, self.context)
            self.assertEqual(ask.calls[1][1], {"plan": "# Own"})
            # No plan file: the input as it came.
            (config / "plans/design-a-pane.md").unlink()
            await self.callback(ask)("ExitPlanMode", {}, self.context)
            self.assertEqual(ask.calls[2][1], {})
        finally:
            claude.sessions._read_session_file = read  # type: ignore[assignment]
            del os.environ["CLAUDE_CONFIG_DIR"]

    def test_an_approved_plan_carries_what_strata_adds(self) -> None:
        answer = {"decision": "allow", "planAppend": "The user approved your plan."}
        result = permission_result({"plan": "# Pane\n"}, answer)
        assert isinstance(result, PermissionResultAllow)
        self.assertEqual(result.updated_input, {"plan": "# Pane\n\nThe user approved your plan."})
        result = permission_result({}, answer)
        assert isinstance(result, PermissionResultAllow)
        self.assertEqual(result.updated_input, {"plan": "The user approved your plan."})
