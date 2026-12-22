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


if __name__ == "__main__":
    unittest.main()
