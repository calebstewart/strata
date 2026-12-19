"""SDK messages to wire JSON: the shape strata-core reads
(crates/strata-core/src/agents/fixtures/agent-sdk/turn.jsonl)."""

from __future__ import annotations

import json
import unittest

from claude_agent_sdk import (
    AssistantMessage,
    ResultMessage,
    SystemMessage,
    TextBlock,
    ToolResultBlock,
    ToolUseBlock,
    UserMessage,
)

from strata_sidecar.wire import MAX_MESSAGE, MAX_STRING, fit, to_wire


class WireTest(unittest.TestCase):
    def test_messages_and_blocks_are_tagged(self) -> None:
        self.assertEqual(
            to_wire(SystemMessage(subtype="init", data={"session_id": "s", "cwd": "/x"})),
            {"type": "system", "subtype": "init", "data": {"session_id": "s", "cwd": "/x"}},
        )
        message = to_wire(
            AssistantMessage(
                content=[
                    TextBlock(text="Running them."),
                    ToolUseBlock(id="toolu_1", name="Bash", input={"command": "cargo test"}),
                ],
                model="claude-opus-5-5",
            )
        )
        self.assertEqual(message["type"], "assistant")
        self.assertEqual(
            message["content"],
            [
                {"type": "text", "text": "Running them."},
                {"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "cargo test"}},
            ],
        )
        self.assertIsNone(message["parent_tool_use_id"])

        user = to_wire(UserMessage(content=[ToolResultBlock(tool_use_id="toolu_1", content="ok")]))
        self.assertEqual(user["type"], "user")
        self.assertEqual(
            user["content"], [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok", "is_error": None}]
        )

        result = to_wire(
            ResultMessage(
                subtype="success",
                duration_ms=10,
                duration_api_ms=8,
                is_error=False,
                num_turns=1,
                session_id="s",
                result="Done.",
                total_cost_usd=0.01,
                terminal_reason="completed",
            )
        )
        self.assertEqual(
            {k: result[k] for k in ("type", "subtype", "is_error", "result", "terminal_reason", "total_cost_usd")},
            {
                "type": "result",
                "subtype": "success",
                "is_error": False,
                "result": "Done.",
                "terminal_reason": "completed",
                "total_cost_usd": 0.01,
            },
        )

    def test_long_strings_are_cut_and_said_to_be(self) -> None:
        whole = to_wire(UserMessage(content=[ToolResultBlock(tool_use_id="t", content="x" * 100_000)]))
        self.assertEqual(len(whole["content"][0]["content"]), 100_000)
        user, truncated = fit(whole)
        self.assertTrue(truncated)
        content = user["content"][0]["content"]
        self.assertEqual(len(content), MAX_STRING + 1)
        self.assertTrue(content.endswith("…"))
        # Nothing cut, nothing said.
        self.assertEqual(fit({"type": "user", "content": "short"}), ({"type": "user", "content": "short"}, False))

    def test_a_whole_message_stays_under_the_line_limit(self) -> None:
        # Many strings, each under the string limit: cut shorter until the
        # message fits.
        many = {"type": "user", "content": [{"type": "text", "text": "y" * 4000} for _ in range(500)]}
        out, truncated = fit(many)
        self.assertTrue(truncated)
        self.assertLessEqual(len(json.dumps(out, separators=(",", ":")).encode()), MAX_MESSAGE)
        self.assertEqual(len(out["content"]), 500)
        # Too many items for any string length: the plain fields stay.
        huge = {"type": "result", "uuid": "u1", "is_error": False, "content": [[0] * 100 for _ in range(10_000)]}
        out, truncated = fit(huge)
        self.assertTrue(truncated)
        self.assertEqual(out, {"type": "result", "uuid": "u1", "is_error": False})
        out, truncated = fit({"type": "x" * 10, "content": [[0] * 100 for _ in range(10_000)]}, max_bytes=8)
        self.assertTrue(truncated)
        self.assertEqual(out, {"type": "x" * 10})


if __name__ == "__main__":
    unittest.main()
