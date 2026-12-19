"""The hosted sessions, and the `agent.host.*` methods strata-core calls.

strata-core decides everything (which sessions exist, what they are asked);
the host runs them and reports back what each one says. It keeps just
enough to tell strata-core where things stand when it (re)attaches: which
sessions are open, whether a turn is running, and the last turn's result.
That is how a restart of strata-core loses nothing: the next attach brings
it up to date.
"""

from __future__ import annotations

import asyncio
import logging
from dataclasses import dataclass, field
from typing import Any

from .backend import Backend, Session
from .core import INTERNAL_ERROR, INVALID_PARAMS, NOT_FOUND, Connection, ConnectionClosed, RpcError

log = logging.getLogger(__name__)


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
    pump: asyncio.Task[None] | None = field(default=None, repr=False)


def _str(params: dict[str, Any], name: str, optional: bool = False) -> str | None:
    value = params.get(name)
    if value is None and optional:
        return None
    if not isinstance(value, str) or not value:
        raise RpcError(INVALID_PARAMS, f"{name} must be a non-empty string")
    return value


class Host:
    def __init__(self, backend: Backend):
        self._backend = backend
        self.sessions: dict[str, Hosted] = {}
        self._core: Connection | None = None
        # Reports go out one at a time, each answered before the next, so
        # strata-core applies them in the order they happened.
        self._report_lock = asyncio.Lock()
        # Opening a session takes a while; two spawns of one session must
        # not both open it.
        self._opening: dict[str, asyncio.Lock] = {}

    @property
    def handlers(self):
        return {
            "agent.host.spawn": self.spawn,
            "agent.host.prompt": self.prompt,
            "agent.host.interrupt": self.interrupt,
            "agent.host.stop": self.stop,
        }

    # ---- strata-core's connection ----

    async def attach(self, core: Connection) -> None:
        """Makes `core` the connection reports go to, and tells strata-core
        which sessions are open."""
        # Under the report lock: nothing that happens between the snapshot
        # and the attachment can be lost.
        async with self._report_lock:
            sessions = [
                {"session": h.session, "busy": h.busy, "lastResult": h.last_result}
                for h in self.sessions.values()
            ]
            await core.call("agent.host.attach", {"sessions": sessions})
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
        prompt = _str(params, "prompt", optional=True)
        resume = bool(params.get("resume", False))
        assert session is not None and cwd is not None
        lock = self._opening.setdefault(session, asyncio.Lock())
        async with lock:
            hosted = self.sessions.get(session)
            if hosted is None:
                log.info("%s session %s in %s", "resuming" if resume else "starting", session, cwd)
                try:
                    handle = await self._backend.open(session, cwd, resume)
                except Exception as err:
                    log.warning("cannot start session %s: %s", session, err)
                    raise RpcError(INTERNAL_ERROR, f"cannot start Claude Code: {err}") from err
                hosted = Hosted(session=session, cwd=cwd, handle=handle)
                self.sessions[session] = hosted
                hosted.pump = asyncio.create_task(self._pump(hosted))
        if prompt is not None:
            await self._send(hosted, prompt)
        return {}

    async def prompt(self, params: dict[str, Any]) -> dict[str, Any]:
        hosted = self._get(_str(params, "session"))
        prompt = _str(params, "prompt")
        assert prompt is not None
        await self._send(hosted, prompt)
        return {}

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

    async def _send(self, hosted: Hosted, prompt: str) -> None:
        hosted.busy = True
        try:
            await hosted.handle.send(prompt)
        except Exception as err:
            hosted.busy = False
            raise RpcError(INTERNAL_ERROR, f"cannot send the prompt: {err}") from err

    async def _close(self, hosted: Hosted) -> None:
        log.info("closing session %s", hosted.session)
        hosted.closing = True
        try:
            await hosted.handle.close()
        finally:
            if hosted.pump is not None:
                await asyncio.gather(hosted.pump, return_exceptions=True)

    async def _pump(self, hosted: Hosted) -> None:
        """Forwards one session's messages until it ends."""
        error: str | None = None
        try:
            async for message in hosted.handle.messages():
                if message.get("type") == "result":
                    hosted.busy = False
                    hosted.last_result = message
                await self._report(
                    "agent.host.message", {"session": hosted.session, "message": message}
                )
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
