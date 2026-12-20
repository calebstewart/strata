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
        self._closed = asyncio.Event()
        FakeClient.instances.append(self)

    async def connect(self) -> None:
        pass

    async def get_server_info(self) -> dict[str, Any]:
        return {"commands": [{"name": "model", "description": "Set the AI model"}]}

    async def query(self, prompt: str) -> None:
        self.prompts.append(prompt)

    async def interrupt(self) -> None:
        self.interrupted = True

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
        await asyncio.wait_for(session.interrupt(), 2)
        client = FakeClient.instances[0]
        self.assertEqual(client.prompts, ["hello"])
        self.assertTrue(client.interrupted)

        await asyncio.wait_for(session.close(), 2)
        self.assertIsNone(session.error)


if __name__ == "__main__":
    unittest.main()
