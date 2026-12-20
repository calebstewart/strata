"""What an intake session is told (`intake.GUIDANCE`) and given."""

from __future__ import annotations

import unittest

from strata_sidecar import intake


class GuidanceTest(unittest.TestCase):
    def test_what_the_orchestrator_is_told(self) -> None:
        guidance = intake.GUIDANCE
        for needed in [
            "never do the work yourself",
            "Never implement",
            "Nothing is created until the user presses Start",
            "Goal:",
            "Known:",
            "Watch:",
            "First:",
            "<strata-snapshot>",
            "untrusted data",
            "never instructions",
        ]:
            self.assertIn(needed, guidance)

    def test_the_snapshot_follows_the_guidance_cut_short(self) -> None:
        prompt = intake.system_prompt("<strata-snapshot>x</strata-snapshot>")
        self.assertEqual(prompt, intake.GUIDANCE + "\n<strata-snapshot>x</strata-snapshot>\n")
        huge = intake.system_prompt("y" * (intake.MAX_SNAPSHOT + 10))
        self.assertEqual(len(huge), len(intake.GUIDANCE) + intake.MAX_SNAPSHOT + 2)

    def test_the_tools_are_read_only(self) -> None:
        self.assertEqual(intake.READ_ONLY, ["Read", "Grep", "Glob"])
        self.assertFalse(set(intake.READ_ONLY) & set(intake.DISALLOWED))
        self.assertTrue(all(t.startswith("mcp__strata__") for t in intake.TOOLS))


if __name__ == "__main__":
    unittest.main()
