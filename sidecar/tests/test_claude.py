"""The SDK backend's options, built without connecting: nothing here starts
Claude Code."""

from __future__ import annotations

import unittest

from claude_agent_sdk import PermissionResultDeny, ToolPermissionContext

from strata_sidecar.claude import ClaudeBackend


class OptionsTest(unittest.IsolatedAsyncioTestCase):
    def test_new_and_resumed_sessions(self) -> None:
        backend = ClaudeBackend("/nix/store/x-claude-code/bin/claude")
        new = backend.options("s1", "/src/x", resume=False)
        self.assertEqual((new.session_id, new.resume), ("s1", None))
        self.assertEqual(str(new.cwd), "/src/x")
        self.assertEqual(str(new.cli_path), "/nix/store/x-claude-code/bin/claude")
        # The user's own settings and login, as in a terminal; no API key or
        # config directory of strata's.
        self.assertIsNone(new.setting_sources)
        self.assertNotIn("ANTHROPIC_API_KEY", new.env)
        self.assertNotIn("CLAUDE_CONFIG_DIR", new.env)
        resumed = backend.options("s1", "/src/x", resume=True)
        self.assertEqual((resumed.session_id, resumed.resume), (None, "s1"))
        self.assertIsNone(ClaudeBackend().options("s", "/", False).cli_path)

    async def test_nothing_is_approved_yet(self) -> None:
        options = ClaudeBackend().options("s1", "/src/x", resume=False)
        assert options.can_use_tool is not None
        answer = await options.can_use_tool("Bash", {"command": "rm -r x"}, ToolPermissionContext())
        self.assertIsInstance(answer, PermissionResultDeny)
        self.assertIn("Bash", answer.message)


if __name__ == "__main__":
    unittest.main()
