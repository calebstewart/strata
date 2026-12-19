"""strata's agent host: one process that runs every strata-hosted Claude Code
session through the Agent SDK, driven by strata-core over its socket.

- `core`: the connection to strata-core (JSON-RPC both ways).
- `host`: the sessions, and the `agent.host.*` methods strata-core calls.
- `backend`: the seam between the host and the SDK. `claude` is the real
  one; tests use a fake, so they never start Claude Code.
- `wire`: SDK messages as the JSON strata-core reads.

docs/protocol.md ("Agent host") is the reference for the protocol.
"""

__version__ = "0.1.0"
