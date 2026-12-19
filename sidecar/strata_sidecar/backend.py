"""The seam between the host and the Agent SDK.

The host only needs to open a session, send it prompts, interrupt it, close
it and read what it says. `claude.ClaudeBackend` does that with the SDK;
the tests use a fake, so they never start Claude Code or reach the API.
"""

from __future__ import annotations

from collections.abc import AsyncIterator
from typing import Any, Protocol


class Session(Protocol):
    """One open Claude Code session."""

    async def send(self, prompt: str) -> None:
        """Sends a prompt. Returns once it is sent, not when the turn ends."""

    async def interrupt(self) -> None:
        """Stops the running turn; the session stays open."""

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


class Backend(Protocol):
    async def open(self, session: str, cwd: str, resume: bool) -> Session:
        """Starts Claude Code in `cwd` with the session id `session`: a new
        session, or (`resume`) the existing one with that id, from its
        transcript. Raises if it cannot be started."""
        ...
