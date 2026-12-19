"""SDK messages as the JSON strata-core reads (`agent.host.message`).

Each message is its SDK object with a `type` and its fields under their SDK
names; content blocks are tagged the same way. That is close to Claude Code's
own stream-json, which the Python SDK parses into these objects:

    {"type": "assistant", "content": [{"type": "tool_use", "id": "toolu_1",
     "name": "Bash", "input": {"command": "cargo test"}}], "model": ..., ...}

strata-core maps them onto agent states (crates/strata-core/src/agents/sdk.rs)
and ignores what it does not know, so a newer SDK's messages pass through
under a type made from their class name.

Before a message is sent, `fit` bounds it: strings are cut to `MAX_STRING`
characters (a tool result can be a whole file, and nothing strata-core reads
needs more), and the whole message to `MAX_MESSAGE` bytes, since strata-core
refuses lines over 1 MiB and closes the connection. Whether anything was cut
goes with it (`truncated`), so a client can tell a shortened tool call from
the one that runs.
"""

from __future__ import annotations

import dataclasses
import json
import re
from typing import Any

import claude_agent_sdk as sdk

MAX_STRING = 4096
# One message as sent, in bytes: well under strata-core's 1 MiB line limit,
# with room for the request around it.
MAX_MESSAGE = 256 * 1024
# String lengths tried in turn until a message fits.
_LIMITS = (MAX_STRING, 1024, 256, 64)

# Most specific first: subclasses of SystemMessage are still `system`
# (their `subtype` says which), as on the wire.
_MESSAGE_TYPES = [
    ("UserMessage", "user"),
    ("AssistantMessage", "assistant"),
    ("SystemMessage", "system"),
    ("ResultMessage", "result"),
    ("StreamEvent", "stream_event"),
    ("RateLimitEvent", "rate_limit_event"),
]
_BLOCK_TYPES = [
    ("TextBlock", "text"),
    ("ThinkingBlock", "thinking"),
    ("ToolUseBlock", "tool_use"),
    ("ToolResultBlock", "tool_result"),
    ("ServerToolUseBlock", "server_tool_use"),
    ("ServerToolResultBlock", "server_tool_result"),
]


def _classes(pairs: list[tuple[str, str]]) -> list[tuple[type, str]]:
    # An older SDK may lack some of these.
    return [(cls, tag) for name, tag in pairs if (cls := getattr(sdk, name, None)) is not None]


_MESSAGES = _classes(_MESSAGE_TYPES)
_BLOCKS = _classes(_BLOCK_TYPES)


def _snake(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower().removesuffix("_message")


def _tag(obj: Any, table: list[tuple[type, str]]) -> str | None:
    for cls, tag in table:
        if isinstance(obj, cls):
            return tag
    return None


def _value(value: Any) -> Any:
    if isinstance(value, str) or value is None or isinstance(value, (bool, int, float)):
        return value
    if isinstance(value, dict):
        return {str(k): _value(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [_value(v) for v in value]
    if dataclasses.is_dataclass(value) and not isinstance(value, type):
        return _object(value, _tag(value, _BLOCKS))
    return str(value)


def _object(obj: Any, tag: str | None) -> dict[str, Any]:
    out: dict[str, Any] = {} if tag is None else {"type": tag}
    for f in dataclasses.fields(obj):
        if f.name == "type" and tag is not None:
            continue
        out[f.name] = _value(getattr(obj, f.name))
    return out


def to_wire(message: Any) -> dict[str, Any]:
    """One SDK message as wire JSON, whole: `fit` bounds it for sending."""
    if isinstance(message, dict):
        return _value(message)
    if not dataclasses.is_dataclass(message):
        return {"type": "unknown", "value": str(message)}
    tag = _tag(message, _MESSAGES) or _snake(type(message).__name__)
    return _object(message, tag)


def _cut(value: Any, limit: int, cut: list[bool]) -> Any:
    if isinstance(value, str):
        if len(value) <= limit:
            return value
        cut[0] = True
        return value[:limit] + "…"
    if isinstance(value, dict):
        return {k: _cut(v, limit, cut) for k, v in value.items()}
    if isinstance(value, list):
        return [_cut(v, limit, cut) for v in value]
    return value


def _size(value: Any) -> int:
    # As the connection encodes it (core.Connection).
    return len(json.dumps(value, separators=(",", ":")).encode())


def fit(value: Any, max_bytes: int = MAX_MESSAGE) -> tuple[Any, bool]:
    """`value` (wire JSON) bounded for strata-core, and whether anything was
    cut. Strings are cut to `MAX_STRING` characters, then shorter while the
    whole is over `max_bytes`; if even that is too big (a huge list), only
    the top level's plain fields stay. The flag lets strata-core tell what
    it shows from what runs: a tool runs with its whole input."""
    for limit in _LIMITS:
        cut = [False]
        out = _cut(value, limit, cut)
        if _size(out) <= max_bytes:
            return out, cut[0]
    if isinstance(value, dict):
        scalars = {
            k: v for k, v in value.items() if v is None or isinstance(v, (str, bool, int, float))
        }
        out = _cut(scalars, _LIMITS[-1], [False])
        if _size(out) <= max_bytes:
            return out, True
    if isinstance(value, dict):
        return {"type": _cut(value.get("type"), _LIMITS[-1], [False])}, True
    return None, True
