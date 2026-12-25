"""ClaudeSession itself, with a fake SDK client in place of Claude Code (no
process is started and nothing reaches the API)."""

from __future__ import annotations

import asyncio
import unittest
from types import SimpleNamespace
from typing import Any
from unittest import mock

from strata_sidecar import claude


class FakeClient:
    """Just enough of SuggestingClient for ClaudeSession: it connects,
    reports one slash command, records prompts and waits to be closed."""

    instances: list[FakeClient] = []

    def __init__(self, options: Any = None):
        self.options = options
        self.prompts: list[str] = []
        self.interrupted = False
        self.models: list[str | None] = []
        self.modes: list[str] = []
        self._closed = asyncio.Event()
        FakeClient.instances.append(self)

    async def connect(self) -> None:
        pass

    async def get_server_info(self) -> dict[str, Any]:
        return {"commands": [{"name": "model", "description": "Set the AI model"}]}

    async def query(self, prompt: Any) -> None:
        if isinstance(prompt, str):
            self.prompts.append(prompt)
            return
        # Streamed messages, as `user_message` makes one.
        async for message in prompt:
            self.prompts.append(message)

    async def interrupt(self) -> None:
        self.interrupted = True

    async def set_model(self, model: str | None) -> None:
        self.models.append(model)

    async def set_permission_mode(self, mode: str) -> None:
        self.modes.append(mode)

    async def disconnect(self) -> None:
        self._closed.set()

    async def receive_messages(self):
        await self._closed.wait()
        return
        yield  # an async generator that yields nothing


class SessionTest(unittest.IsolatedAsyncioTestCase):
    def setUp(self) -> None:
        FakeClient.instances.clear()
        patcher = mock.patch.object(claude, "SuggestingClient", FakeClient)
        patcher.start()
        self.addCleanup(patcher.stop)

    async def test_a_session_takes_prompts_after_reporting_its_commands(self) -> None:
        # The slash-command list once replaced the session's command queue,
        # so every session ended right after it started (#87).
        session = claude.ClaudeSession(SimpleNamespace(resume=None, session_id="s1"))
        await session.start()
        self.assertEqual([c["name"] for c in session.commands], ["model"])

        await asyncio.wait_for(session.send("hello"), 2)
        await asyncio.wait_for(session.send("and then", "u1"), 2)
        blocks = [{"type": "text", "text": "see"}, {"type": "image", "source": {"type": "base64"}}]
        await asyncio.wait_for(session.send("see", "u2", blocks), 2)
        await asyncio.wait_for(session.interrupt(), 2)
        client = FakeClient.instances[0]
        self.assertEqual(
            client.prompts,
            [
                "hello",
                {
                    "type": "user",
                    "uuid": "u1",
                    "message": {"role": "user", "content": "and then"},
                    "parent_tool_use_id": None,
                },
                {
                    "type": "user",
                    "uuid": "u2",
                    "message": {"role": "user", "content": blocks},
                    "parent_tool_use_id": None,
                },
            ],
        )
        self.assertTrue(client.interrupted)

        await asyncio.wait_for(session.close(), 2)
        self.assertIsNone(session.error)

    async def test_the_model_and_mode_change_through_the_client(self) -> None:
        options = claude.ClaudeBackend().options("s1", "/src/x", False, None, mode="plan")  # type: ignore[arg-type]
        session = claude.ClaudeSession(options)
        await session.start()
        await asyncio.wait_for(session.set_model("sonnet"), 2)
        await asyncio.wait_for(session.set_model(None), 2)
        self.assertTrue(await asyncio.wait_for(session.set_mode("acceptEdits"), 2))
        # Bypass in a session not started in it: refused, Claude Code not
        # asked (it would refuse too).
        self.assertFalse(await asyncio.wait_for(session.set_mode("bypassPermissions"), 2))
        client = FakeClient.instances[0]
        self.assertEqual(client.models, ["sonnet", None])
        self.assertEqual(client.modes, ["acceptEdits"])
        await asyncio.wait_for(session.close(), 2)

    async def test_a_session_started_in_bypass_can_go_back_to_it(self) -> None:
        options = claude.ClaudeBackend().options("s1", "/src/x", False, None, mode="bypassPermissions")  # type: ignore[arg-type]
        session = claude.ClaudeSession(options)
        await session.start()
        self.assertTrue(await asyncio.wait_for(session.set_mode("default"), 2))
        self.assertTrue(await asyncio.wait_for(session.set_mode("bypassPermissions"), 2))
        self.assertEqual(FakeClient.instances[0].modes, ["default", "bypassPermissions"])
        await asyncio.wait_for(session.close(), 2)


    async def test_a_session_for_plan_mode_starts_where_plan_leads(self) -> None:
        # Claude Code leaves plan for the mode it was in before it, so the
        # session starts there and is switched to plan before any prompt.
        self.addCleanup(claude.MODES.pop, "s1", None)
        backend = claude.ClaudeBackend()
        session = await backend.open("s1", "/src/x", False, None, mode="plan", plan_exit="auto")  # type: ignore[arg-type]
        client = FakeClient.instances[0]
        self.assertEqual((client.options.permission_mode, client.modes), ("auto", ["plan"]))
        self.assertEqual(claude.MODES["s1"], "plan")
        await asyncio.wait_for(session.send("hello"), 2)
        self.assertEqual(client.prompts, ["hello"])
        await asyncio.wait_for(session.close(), 2)
        # Without a mode to lead to, the user's settings (no mode given).
        session = await backend.open("s1", "/src/x", True, None, mode="plan")  # type: ignore[arg-type]
        client = FakeClient.instances[1]
        self.assertEqual((client.options.permission_mode, client.modes), (None, ["plan"]))
        await asyncio.wait_for(session.close(), 2)
        # In any other mode, no switch.
        session = await backend.open("s1", "/src/x", True, None, mode="default", plan_exit="auto")  # type: ignore[arg-type]
        client = FakeClient.instances[2]
        self.assertEqual((client.options.permission_mode, client.modes), ("default", []))
        await asyncio.wait_for(session.close(), 2)

    async def test_a_session_that_cannot_enter_plan_mode_does_not_start(self) -> None:
        class NoPlan(FakeClient):
            async def set_permission_mode(self, mode: str) -> None:
                raise RuntimeError("no plan mode")

        with mock.patch.object(claude, "SuggestingClient", NoPlan):
            options = claude.ClaudeBackend().options("s1", "/src/x", False, None, mode="auto")  # type: ignore[arg-type]
            session = claude.ClaudeSession(options, then_plan=True)
            with self.assertRaises(RuntimeError):
                await asyncio.wait_for(session.start(), 2)
        # It was closed again.
        self.assertTrue(FakeClient.instances[0]._closed.is_set())


class ContextClient(FakeClient):
    """Sends a turn's result and a compaction's boundary, and answers the
    context asks after them: the first fails, the second answers."""

    def __init__(self, options: Any = None):
        super().__init__(options)
        self.asks = 0

    async def get_context_usage(self) -> dict[str, Any]:
        self.asks += 1
        if self.asks == 1:
            raise RuntimeError("not now")
        return {
            "categories": [{"name": "Messages", "tokens": 9, "color": "x"}],
            "totalTokens": 62_000,
            "maxTokens": 167_000,
            "rawMaxTokens": 200_000,
            "percentage": 31.0,
            "model": "claude-opus-5-5",
            "isAutoCompactEnabled": True,
            "autoCompactThreshold": 100_000,
        }

    async def receive_messages(self):
        yield {"type": "result", "subtype": "success"}
        yield {"type": "assistant", "content": []}
        yield {"type": "system", "subtype": "compact_boundary", "data": {}}
        await self._closed.wait()


class ContextTest(unittest.IsolatedAsyncioTestCase):
    def setUp(self) -> None:
        patcher = mock.patch.object(claude, "SuggestingClient", ContextClient)
        patcher.start()
        self.addCleanup(patcher.stop)

    async def test_the_context_is_asked_about_after_a_result_and_a_compaction(self) -> None:
        session = claude.ClaudeSession(SimpleNamespace(resume=None, session_id="s1"))
        await session.start()
        seen: list[dict[str, Any]] = []

        async def read() -> None:
            async for message in session.messages():
                seen.append(message)
                if message["type"] == "strata_context":
                    return

        await asyncio.wait_for(read(), 2)
        # The failed ask after the result is skipped; the one after the
        # boundary follows it, without the breakdown.
        self.assertEqual([m["type"] for m in seen], ["result", "assistant", "system", "strata_context"])
        self.assertEqual(
            seen[-1],
            {
                "type": "strata_context",
                "total_tokens": 62_000,
                "raw_max_tokens": 200_000,
                "auto_compact_threshold": 100_000,
            },
        )
        await asyncio.wait_for(session.close(), 2)
        self.assertIsNone(session.error)

    async def test_a_slow_context_ask_holds_up_nothing(self) -> None:
        # Claude Code takes its time counting: a stop and a prompt still go
        # through at once.
        answer = asyncio.Event()

        async def slow(self: ContextClient) -> dict[str, Any]:
            await answer.wait()
            return {"totalTokens": 1, "rawMaxTokens": 10, "isAutoCompactEnabled": False}

        with mock.patch.object(ContextClient, "get_context_usage", slow):
            session = claude.ClaudeSession(SimpleNamespace(resume=None, session_id="s1"))
            await session.start()
            await asyncio.sleep(0)
            await asyncio.wait_for(session.interrupt(), 1)
            await asyncio.wait_for(session.send("go on"), 1)
            client = FakeClient.instances[-1]
            self.assertTrue(client.interrupted)
            self.assertEqual(client.prompts, ["go on"])
            answer.set()
            await asyncio.wait_for(session.close(), 2)

    def test_without_auto_compact_there_is_no_threshold(self) -> None:
        usage = {"totalTokens": 5, "rawMaxTokens": 10, "isAutoCompactEnabled": False, "autoCompactThreshold": 8}
        self.assertIsNone(claude.context_message(usage)["auto_compact_threshold"])  # type: ignore[index]
        self.assertIsNone(claude.context_message({"totalTokens": 5}))
        self.assertIsNone(claude.context_message(None))


if __name__ == "__main__":
    unittest.main()
