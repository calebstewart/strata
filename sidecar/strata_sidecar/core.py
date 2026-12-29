"""The connection to strata-core: newline-delimited JSON-RPC 2.0 over its unix
socket, in both directions.

The sidecar calls strata-core (`agent.host.attach`, `.message`, `.closed`)
and strata-core calls the sidecar back over the same connection
(`agent.host.spawn`, `.prompt`, `.interrupt`, `.stop`). Requests either way
run concurrently and are matched to responses by id.
"""

from __future__ import annotations

import asyncio
import itertools
import json
import logging
import os
import sys
from collections.abc import Awaitable, Callable
from pathlib import Path
from typing import Any

log = logging.getLogger(__name__)

# strata-core refuses longer lines (and closes the connection).
MAX_LINE = 1 << 20

# JSON-RPC and strata error codes (docs/protocol.md).
INVALID_PARAMS = -32602
METHOD_NOT_FOUND = -32601
INTERNAL_ERROR = -32603
NOT_FOUND = -32001

Handler = Callable[[dict[str, Any]], Awaitable[Any]]


class RpcError(Exception):
    def __init__(self, code: int, message: str):
        super().__init__(message)
        self.code = code
        self.message = message

    def to_json(self) -> dict[str, Any]:
        return {"code": self.code, "message": self.message}


class ConnectionClosed(Exception):
    """strata-core went away while a request was waiting."""


def strata_dir() -> Path | None:
    """The directory strata-core's socket and staged attachments are in, if
    there is one: `$XDG_RUNTIME_DIR/strata`, or on macOS
    `~/Library/Application Support/strata` (strata-ipc's `data_dir`)."""
    if sys.platform == "darwin":
        home = os.environ.get("HOME")
        return Path(home, "Library", "Application Support", "strata") if home else None
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    return Path(runtime, "strata") if runtime else None


def socket_path() -> Path:
    """Where strata-core listens: `$STRATA_SOCKET`, or `core.sock` in
    `strata_dir()` (as the strata CLI decides)."""
    if path := os.environ.get("STRATA_SOCKET"):
        return Path(path)
    if (directory := strata_dir()) is None:
        unset = "HOME" if sys.platform == "darwin" else "XDG_RUNTIME_DIR"
        raise RuntimeError(f"neither STRATA_SOCKET nor {unset} is set")
    return directory / "core.sock"


class Connection:
    """One connection to strata-core. `handlers` answer its requests."""

    def __init__(
        self,
        reader: asyncio.StreamReader,
        writer: asyncio.StreamWriter,
        handlers: dict[str, Handler],
    ):
        self._reader = reader
        self._writer = writer
        self._handlers = handlers
        self._ids = itertools.count(1)
        self._pending: dict[int, asyncio.Future[Any]] = {}
        self._tasks: set[asyncio.Task[None]] = set()
        self._closed = False

    @classmethod
    async def open(cls, path: Path, handlers: dict[str, Handler]) -> Connection:
        reader, writer = await asyncio.open_unix_connection(str(path), limit=MAX_LINE)
        return cls(reader, writer, handlers)

    @property
    def closed(self) -> bool:
        return self._closed

    async def call(self, method: str, params: dict[str, Any]) -> Any:
        """Sends a request and waits for strata-core's answer."""
        if self._closed:
            raise ConnectionClosed()
        id = next(self._ids)
        future: asyncio.Future[Any] = asyncio.get_running_loop().create_future()
        self._pending[id] = future
        try:
            try:
                await self._send({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
            except (ConnectionError, OSError) as err:
                self.close()
                raise ConnectionClosed() from err
            return await future
        finally:
            self._pending.pop(id, None)

    async def serve(self) -> None:
        """Reads until strata-core closes the connection: answers its
        requests and hands responses to the calls waiting for them."""
        try:
            while True:
                try:
                    line = await self._reader.readline()
                except (ValueError, asyncio.LimitOverrunError):
                    log.warning("strata-core sent a line that is too long; reconnecting")
                    break
                if not line:
                    break
                try:
                    message = json.loads(line)
                except ValueError:
                    log.warning("strata-core sent something that is not JSON")
                    continue
                if not isinstance(message, dict):
                    continue
                if "method" in message:
                    task = asyncio.create_task(self._answer(message))
                    self._tasks.add(task)
                    task.add_done_callback(self._tasks.discard)
                else:
                    self._resolve(message)
        finally:
            self.close()

    def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        for future in self._pending.values():
            if not future.done():
                future.set_exception(ConnectionClosed())
        self._pending.clear()
        self._writer.close()

    def _resolve(self, message: dict[str, Any]) -> None:
        future = self._pending.get(message.get("id"))  # type: ignore[arg-type]
        if future is None or future.done():
            return
        if (error := message.get("error")) is not None:
            future.set_exception(
                RpcError(error.get("code", INTERNAL_ERROR), error.get("message", "error"))
            )
        else:
            future.set_result(message.get("result"))

    async def _answer(self, request: dict[str, Any]) -> None:
        method = request.get("method")
        id = request.get("id")
        handler = self._handlers.get(method) if isinstance(method, str) else None
        try:
            if handler is None:
                raise RpcError(METHOD_NOT_FOUND, f"unknown method {method}")
            params = request.get("params") or {}
            if not isinstance(params, dict):
                raise RpcError(INVALID_PARAMS, "params must be an object")
            response: dict[str, Any] = {"result": await handler(params)}
        except RpcError as err:
            response = {"error": err.to_json()}
        except Exception as err:  # A handler's bug must not end the connection.
            log.exception("%s failed", method)
            response = {"error": {"code": INTERNAL_ERROR, "message": str(err) or repr(err)}}
        if id is None or self._closed:
            return
        try:
            await self._send({"jsonrpc": "2.0", "id": id, **response})
        except (ConnectionError, OSError):
            pass

    async def _send(self, message: dict[str, Any]) -> None:
        line = json.dumps(message, separators=(",", ":")).encode() + b"\n"
        self._writer.write(line)
        await self._writer.drain()
