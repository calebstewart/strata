"""The host against a fake strata-core and a fake backend: the protocol
both ways, reconnecting, and what a session's end reports. Nothing here
starts Claude Code."""

from __future__ import annotations

import asyncio
import tempfile
import unittest
from pathlib import Path

from strata_sidecar.core import INVALID_PARAMS, METHOD_NOT_FOUND, NOT_FOUND
from strata_sidecar.host import Host
from strata_sidecar.main import run

from .fakes import FakeBackend, FakeCore

RESULT = {"type": "result", "subtype": "success", "is_error": False, "result": "Done."}


class HostTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.path = Path(self.dir.name) / "core.sock"
        self.core = FakeCore(self.path)
        await self.core.start()
        self.backend = FakeBackend()
        self.host = Host(self.backend)
        self.stop = asyncio.Event()
        self.runner = asyncio.create_task(run(self.host, self.path, self.stop))
        self.assertEqual(await self.core.next(), ("agent.host.attach", {"sessions": []}))

    async def asyncTearDown(self) -> None:
        self.stop.set()
        await asyncio.wait_for(self.runner, 5)
        await self.host.stop_all()
        await self.core.stop()
        self.dir.cleanup()

    async def spawn(self, session: str = "s1", prompt: str | None = "fix it", **extra):
        params = {"session": session, "cwd": "/src/x", "prompt": prompt, "resume": False, **extra}
        return await self.core.call("agent.host.spawn", params)

    async def test_a_session_is_spawned_and_reports_in_order(self) -> None:
        reply = await self.spawn()
        self.assertEqual(reply["result"], {})
        (session,) = self.backend.sessions
        self.assertEqual((session.session, session.cwd, session.resume), ("s1", "/src/x", False))
        self.assertEqual(session.prompts, ["fix it"])
        self.assertTrue(self.host.sessions["s1"].busy)

        messages = [
            {"type": "system", "subtype": "init"},
            {"type": "assistant", "content": [{"type": "text", "text": "On it."}]},
            RESULT,
        ]
        for m in messages:
            session.say(m)
        for m in messages:
            self.assertEqual(await self.core.next(), ("agent.host.message", {"session": "s1", "message": m}))
        self.assertFalse(self.host.sessions["s1"].busy)
        self.assertEqual(self.host.sessions["s1"].last_result, RESULT)

        # A follow-up, an interrupt, then a stop: no report of its end.
        self.assertEqual((await self.core.call("agent.host.prompt", {"session": "s1", "prompt": "more"}))["result"], {})
        self.assertEqual(session.prompts, ["fix it", "more"])
        await self.core.call("agent.host.interrupt", {"session": "s1"})
        self.assertEqual(session.interrupts, 1)
        await self.core.call("agent.host.stop", {"session": "s1"})
        self.assertTrue(session.closed)
        self.assertEqual(self.host.sessions, {})
        # Stopping again is no error; prompting a closed session is.
        self.assertEqual((await self.core.call("agent.host.stop", {"session": "s1"}))["result"], {})
        reply = await self.core.call("agent.host.prompt", {"session": "s1", "prompt": "x"})
        self.assertEqual(reply["error"]["code"], NOT_FOUND)
        self.assertTrue(self.core.received.empty())

    async def test_a_spawn_of_an_open_session_only_prompts_it(self) -> None:
        await self.spawn(prompt=None)
        await self.spawn(prompt="again", resume=True)
        (session,) = self.backend.sessions
        self.assertEqual(session.prompts, ["again"])

    async def test_a_session_that_ends_by_itself_is_reported(self) -> None:
        await self.spawn()
        self.backend.sessions[0].die("Claude Code exited with status 1")
        self.assertEqual(
            await self.core.next(),
            ("agent.host.closed", {"session": "s1", "error": "Claude Code exited with status 1"}),
        )
        self.assertEqual(self.host.sessions, {})

    async def test_errors(self) -> None:
        self.backend.fail = "claude: command not found"
        reply = await self.spawn()
        self.assertIn("claude: command not found", reply["error"]["message"])
        reply = await self.core.call("agent.host.spawn", {"session": "", "cwd": "/x"})
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)
        reply = await self.core.call("agent.host.nope", {})
        self.assertEqual(reply["error"]["code"], METHOD_NOT_FOUND)
        self.assertEqual(self.host.sessions, {})

    async def test_a_core_restart_reattaches_with_the_open_sessions(self) -> None:
        await self.spawn("s1")
        await self.spawn("s2")
        s1, s2 = self.backend.sessions
        s2.say(RESULT)
        await self.core.next()

        await self.core.stop()
        # Said while strata-core is away: dropped, but the attach carries it.
        s1.say(RESULT)
        await asyncio.sleep(0.1)
        await self.core.start()
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.attach")
        self.assertEqual(
            sorted(params["sessions"], key=lambda s: s["session"]),
            [
                {"session": "s1", "busy": False, "lastResult": RESULT},
                {"session": "s2", "busy": False, "lastResult": RESULT},
            ],
        )
        # The sessions kept running throughout.
        self.assertFalse(s1.closed or s2.closed)

    async def test_a_refused_attach_is_retried(self) -> None:
        await self.core.stop()
        self.core.errors["agent.host.attach"] = {"code": INVALID_PARAMS, "message": "another agent host is attached already"}
        await self.core.start()
        self.assertEqual((await self.core.next())[0], "agent.host.attach")
        del self.core.errors["agent.host.attach"]
        self.assertEqual((await self.core.next())[0], "agent.host.attach")


if __name__ == "__main__":
    unittest.main()
