"""Fakes for the tests: a backend that never starts Claude Code, and a
strata-core that speaks the protocol over a real unix socket."""

from __future__ import annotations

import asyncio
import json
from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any


class FakeSession:
    def __init__(
        self,
        session: str,
        cwd: str,
        resume: bool,
        ask: Any = None,
        model: str | None = None,
        mode: str | None = None,
        design_tool: Any = None,
        intake_snapshot: str | None = None,
        intake_tool: Any = None,
        plan_exit: str | None = None,
        session_tool: Any = None,
    ):
        self.session = session
        # Where plan mode leads (`planExitMode`).
        self.plan_exit = plan_exit
        self.cwd = cwd
        self.resume = resume
        # What it started with, and the switches it took since.
        self.model = model
        self.mode = mode
        self.models: list[str | None] = []
        self.modes: list[str] = []
        # The permission callback, as the SDK would call it: tests call it
        # (in a task) to make the session ask something.
        self.ask = ask
        # The design tool, as the `strata` MCP server would call it.
        self.design_tool = design_tool
        # The snapshot of an intake session.
        self.intake_snapshot = intake_snapshot
        # An intake session's tools, as the `strata` MCP server would call
        # them.
        self.intake_tool = intake_tool
        # A regular session's proposal tools, as the `strata` MCP server
        # would call them.
        self.session_tool = session_tool
        self.prompts: list[str] = []
        # The uuid each prompt was sent with (None without one).
        self.uuids: list[str | None] = []
        # The content blocks each was sent with (None for text alone).
        self.contents: list[list[dict[str, Any]] | None] = []
        # What `cancel` answers, and the uuids it was asked to cancel.
        self.cancels = True
        self.cancelled: list[str] = []
        # Uuids it answers false for, as Claude Code does for one it took.
        self.refuses: set[str] = set()
        self.delivered: list[str | None] = []
        self.interrupts = 0
        # Renames it took through its process; `takes_renames` False is a
        # Claude Code that refuses them.
        self.renames: list[str] = []
        self.takes_renames = True
        self.closed = False
        self.error: str | None = None
        # As the SDK's server info describes them.
        self.commands: list[dict[str, str]] = []
        self._queue: asyncio.Queue[dict[str, Any] | None] = asyncio.Queue()

    # What the session says, as the test scripts it.
    def say(self, message: dict[str, Any]) -> None:
        self._queue.put_nowait(message)

    def die(self, error: str) -> None:
        self.error = error
        self._queue.put_nowait(None)

    async def send(
        self, prompt: str, uuid: str | None = None, content: list[dict[str, Any]] | None = None
    ) -> None:
        if self.closed:
            raise RuntimeError("closed")
        self.prompts.append(prompt)
        self.uuids.append(uuid)
        self.contents.append(content)

    async def cancel(self, uuid: str) -> bool:
        self.cancelled.append(uuid)
        return self.cancels and uuid not in self.refuses

    async def deliver(self, hold_id: str | None) -> str:
        self.delivered.append(hold_id)
        return "delivered"

    async def interrupt(self) -> None:
        self.interrupts += 1

    async def rename(self, title: str) -> bool:
        if not self.takes_renames:
            return False
        self.renames.append(title)
        return True

    async def set_model(self, model: str | None) -> None:
        self.models.append(model)

    async def set_mode(self, mode: str) -> bool:
        # As Claude Code: bypass only in a session started in it.
        if mode == "bypassPermissions" and self.mode != "bypassPermissions":
            return False
        self.modes.append(mode)
        return True

    async def close(self) -> None:
        self.closed = True
        self._queue.put_nowait(None)

    async def messages(self) -> AsyncIterator[dict[str, Any]]:
        while (message := await self._queue.get()) is not None:
            yield message


class FakeBackend:
    def __init__(self) -> None:
        self.sessions: list[FakeSession] = []
        self.fail: str | None = None
        # What the sessions it opens describe as their slash commands.
        self.commands: list[dict[str, str]] = []
        # The title `title` gives, and the titles written into transcripts
        # (None: the session has no transcript).
        self.the_title: str | None = None
        self.the_pull_request: tuple[str, str] | None = None
        self.pr_facts: dict[str, Any] | None = None
        self.stored: dict[str, str] | None = {}

    async def open(
        self,
        session: str,
        cwd: str,
        resume: bool,
        ask: Any,
        model: str | None = None,
        mode: str | None = None,
        design_tool: Any = None,
        intake_snapshot: str | None = None,
        intake_tool: Any = None,
        plan_exit: str | None = None,
        session_tool: Any = None,
    ) -> FakeSession:
        if self.fail:
            raise RuntimeError(self.fail)
        s = FakeSession(
            session, cwd, resume, ask, model, mode, design_tool, intake_snapshot, intake_tool, plan_exit, session_tool
        )
        s.commands = list(self.commands)
        self.sessions.append(s)
        return s

    async def title(self, session: str, cwd: str) -> str | None:
        return self.the_title

    async def pull_request_text(
        self, session: str, cwd: str, facts: dict[str, Any]
    ) -> tuple[str, str] | None:
        self.pr_facts = facts
        return self.the_pull_request

    async def store_title(self, session: str, cwd: str, title: str) -> bool:
        if self.stored is None:
            return False
        self.stored[session] = title
        return True


class FakeCore:
    """strata-core's end of the socket: records what the sidecar calls
    (answering `{}`), and calls the sidecar back."""

    def __init__(self, path: Path):
        self.path = path
        self.received: asyncio.Queue[tuple[str, dict[str, Any]]] = asyncio.Queue()
        self.errors: dict[str, dict[str, Any]] = {}
        # The same, for the next call of the method only.
        self.errors_once: dict[str, dict[str, Any]] = {}
        # What to answer a method with, instead of `{}`.
        self.results: dict[str, Any] = {}
        self._server: asyncio.AbstractServer | None = None
        self._writer: asyncio.StreamWriter | None = None
        self._connected = asyncio.Event()
        self._pending: dict[int, asyncio.Future[dict[str, Any]]] = {}
        self._next = 1

    async def start(self) -> None:
        self._server = await asyncio.start_unix_server(self._client, str(self.path))

    async def stop(self) -> None:
        assert self._server is not None
        self._server.close()
        if self._writer is not None:
            self._writer.close()
        await self._server.wait_closed()
        self._connected.clear()
        self._writer = None

    async def next(self, timeout: float = 5.0) -> tuple[str, dict[str, Any]]:
        return await asyncio.wait_for(self.received.get(), timeout)

    async def call(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        """Calls the sidecar; returns the whole response."""
        await asyncio.wait_for(self._connected.wait(), 5)
        assert self._writer is not None
        id = self._next
        self._next += 1
        future = asyncio.get_running_loop().create_future()
        self._pending[id] = future
        line = {"jsonrpc": "2.0", "id": id, "method": method, "params": params}
        self._writer.write(json.dumps(line).encode() + b"\n")
        await self._writer.drain()
        return await asyncio.wait_for(future, 5)

    async def _client(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        self._writer = writer
        self._connected.set()
        while line := await reader.readline():
            message = json.loads(line)
            if "method" not in message:
                self._pending.pop(message["id"]).set_result(message)
                continue
            method, params = message["method"], message.get("params", {})
            await self.received.put((method, params))
            if method in self.errors_once:
                reply = {"error": self.errors_once.pop(method)}
            elif method in self.errors:
                reply = {"error": self.errors[method]}
            else:
                reply = {"result": self.results.get(method, {})}
            writer.write(json.dumps({"jsonrpc": "2.0", "id": message["id"], **reply}).encode() + b"\n")
            await writer.drain()
