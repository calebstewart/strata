"""SDK messages as the JSON strata-core reads (`agent.host.message`).

Each message is its SDK object with a `type` and its fields under their SDK
names; content blocks are tagged the same way. That is close to Claude Code's
own stream-json, which the Python SDK parses into these objects:

    {"type": "assistant", "content": [{"type": "tool_use", "id": "toolu_1",
     "name": "Bash", "input": {"command": "cargo test"}}], "model": ..., ...}

strata-core maps them onto agent states (crates/strata-core/src/agents/sdk.rs)
and ignores what it does not know, so a newer SDK's messages pass through
under a type made from their class name.

Strings are cut to `MAX_STRING` characters: a tool result can be a whole
file, strata-core refuses lines over 1 MiB, and nothing it shows needs more.
"""

from __future__ import annotations

import dataclasses
import re
from typing import Any

import claude_agent_sdk as sdk

MAX_STRING = 4096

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


def plain(value: Any) -> Any:
    """`value` as JSON, strings cut to `MAX_STRING` characters."""
    return _value(value)


def _value(value: Any) -> Any:
    if isinstance(value, str):
        return value if len(value) <= MAX_STRING else value[:MAX_STRING] + "…"
    if value is None or isinstance(value, (bool, int, float)):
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
    """One SDK message as wire JSON."""
    if isinstance(message, dict):
        return _value(message)
    if not dataclasses.is_dataclass(message):
        return {"type": "unknown", "value": str(message)}
    tag = _tag(message, _MESSAGES) or _snake(type(message).__name__)
    return _object(message, tag)
