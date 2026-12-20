"""strata's agent host: one process that runs every strata-hosted Claude Code
session through the Agent SDK, driven by strata-core over its socket.

- `core`: the connection to strata-core (JSON-RPC both ways).
- `host`: the sessions, and the `agent.host.*` methods strata-core calls.
- `backend`: the seam between the host and the SDK. `claude` is the real
  one; tests use a fake, so they never start Claude Code.
- `wire`: SDK messages as the JSON strata-core reads.

`build()` is the build identity it attaches with.

docs/protocol.md ("Agent host") is the reference for the protocol.
"""

from __future__ import annotations

from pathlib import Path

__version__ = "0.1.0"


def store_path(path: Path) -> str | None:
    """The Nix store path `path` is in (`/nix/store/<hash>-<name>`), or None
    when it is not in the store."""
    parts = path.parts
    if len(parts) > 3 and parts[:3] == ("/", "nix", "store"):
        return "/nix/store/" + parts[3]
    return None


def build() -> str | None:
    """This sidecar's build identity, which it reports when it attaches:
    the store path of the package it runs from, which every build changes.
    strata-core compares it with the one the home-manager module gave it,
    and restarts a sidecar on another build once its agents are idle. None
    outside the store (a checkout)."""
    return store_path(Path(__file__).resolve())
