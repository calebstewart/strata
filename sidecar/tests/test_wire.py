"""SDK messages to wire JSON: the shape strata-core reads
(crates/strata-core/src/agents/fixtures/agent-sdk/turn.jsonl)."""

from __future__ import annotations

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

from strata_sidecar.wire import MAX_STRING, to_wire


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

    def test_long_strings_are_cut(self) -> None:
        user = to_wire(UserMessage(content=[ToolResultBlock(tool_use_id="t", content="x" * 100_000)]))
        content = user["content"][0]["content"]
        self.assertEqual(len(content), MAX_STRING + 1)
        self.assertTrue(content.endswith("…"))


if __name__ == "__main__":
    unittest.main()
