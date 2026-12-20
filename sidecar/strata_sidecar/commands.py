"""A session's slash commands, for the agent window's `/` popup.

Two sources, merged:

- The SDK's server info (`ClaudeSDKClient.get_server_info()`), known as soon
  as the session is open: `commands`, each `{"name", "description",
  "argumentHint"}`.
- The `system`/`init` message Claude Code sends at the start of each turn:
  `slash_commands` (names), `skills` (which of them are skills) and
  `terminal_slash_commands` (those bound to a terminal, such as `exit`,
  which a hosted session cannot run).

Each command comes out as `{"name", "description", "hint", "kind"}`, sorted
by name. `kind` is `plugin` for a plugin's (`plugin:name`), `skill` for one
the init message lists as a skill, `builtin` for the rest, and `None` while
no init message has said which are skills.
"""

from __future__ import annotations

from typing import Any

# What strata-core takes (crates/strata-core/src/agents/commands.rs).
MAX_COMMANDS = 1000
MAX_NAME = 128
MAX_DESCRIPTION = 512
MAX_HINT = 128


def _strings(value: Any) -> list[str]:
    if not isinstance(value, list):
        return []
    return [v.removeprefix("/") for v in value if isinstance(v, str) and v]


def _valid(name: str) -> bool:
    return 0 < len(name) <= MAX_NAME and all(c.isalnum() or c in "_-.:" for c in name) and name.isascii()


def described(server_info: Any) -> list[dict[str, str]]:
    """The commands in the SDK's server info, as `{"name", "description",
    "hint"}`. Anything not shaped as expected is left out."""
    if not isinstance(server_info, dict):
        return []
    out = []
    for c in server_info.get("commands") or []:
        if not isinstance(c, dict) or not isinstance(c.get("name"), str):
            continue
        description = c.get("description")
        hint = c.get("argumentHint")
        out.append(
            {
                "name": c["name"].removeprefix("/"),
                "description": description if isinstance(description, str) else "",
                "hint": hint if isinstance(hint, str) else "",
            }
        )
    return out


def merge(described: list[dict[str, str]], init: dict[str, Any] | None) -> list[dict[str, Any]]:
    """The session's commands from what the server info `described` and the
    last init message's data (`init`, if one came)."""
    terminal = set(_strings((init or {}).get("terminal_slash_commands")))
    skills = set(_strings(init.get("skills"))) if init is not None else None
    by_name: dict[str, dict[str, Any]] = {}
    for c in described:
        by_name.setdefault(c["name"], {**c})
    if init is not None:
        for name in _strings(init.get("slash_commands")) + sorted(skills or ()):
            by_name.setdefault(name, {"name": name, "description": "", "hint": ""})
    out = []
    for name in sorted(by_name):
        if name in terminal or not _valid(name):
            continue
        c = by_name[name]
        if ":" in name:
            kind = "plugin"
        elif skills is None:
            kind = None
        elif name in skills:
            kind = "skill"
        else:
            kind = "builtin"
        out.append(
            {
                "name": name,
                "description": " ".join(c["description"].split())[:MAX_DESCRIPTION],
                "hint": " ".join(c["hint"].split())[:MAX_HINT],
                "kind": kind,
            }
        )
    return out[:MAX_COMMANDS]
