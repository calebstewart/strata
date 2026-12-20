"""A session's slash commands, merged from the server info and the init
message. Synthetic data: nothing here starts Claude Code."""

from __future__ import annotations

import unittest

from strata_sidecar.commands import MAX_DESCRIPTION, described, merge


class CommandsTest(unittest.TestCase):
    def test_server_info_is_read_leniently(self) -> None:
        self.assertEqual(described(None), [])
        self.assertEqual(described({"commands": "nope"}), [])
        info = {
            "commands": [
                {"name": "/compact", "description": "Clear history", "argumentHint": "[focus]"},
                {"name": "cost"},
                {"description": "no name"},
                "junk",
            ]
        }
        self.assertEqual(
            described(info),
            [
                {"name": "compact", "description": "Clear history", "hint": "[focus]"},
                {"name": "cost", "description": "", "hint": ""},
            ],
        )

    def test_merge(self) -> None:
        info = [
            {"name": "compact", "description": "Clear history\n but  keep a summary", "hint": ""},
            {"name": "exit", "description": "Exit the REPL", "hint": ""},
            {"name": "bad name", "description": "", "hint": ""},
            {"name": "long", "description": "x" * 2000, "hint": ""},
        ]
        # Before an init message: kinds unknown, but a plugin's is a plugin's.
        self.assertEqual(
            [(c["name"], c["kind"]) for c in merge(info + [{"name": "p:c", "description": "", "hint": ""}], None)],
            [("compact", None), ("exit", None), ("long", None), ("p:c", "plugin")],
        )
        init = {
            "slash_commands": ["compact", "exit", "context", "/debug"],
            "skills": ["code-review"],
            "terminal_slash_commands": ["exit"],
        }
        out = merge(info, init)
        self.assertEqual(
            [(c["name"], c["kind"]) for c in out],
            [
                ("code-review", "skill"),
                ("compact", "builtin"),
                ("context", "builtin"),
                ("debug", "builtin"),
                ("long", "builtin"),
            ],
        )
        compact = next(c for c in out if c["name"] == "compact")
        self.assertEqual(compact["description"], "Clear history but keep a summary")
        self.assertEqual(len(next(c for c in out if c["name"] == "long")["description"]), MAX_DESCRIPTION)
        # An init message without the fields says nothing is a skill.
        self.assertEqual([c["kind"] for c in merge(info[:1], {})], ["builtin"])


if __name__ == "__main__":
    unittest.main()
