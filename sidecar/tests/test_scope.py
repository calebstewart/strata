"""The agent launcher: the probe that decides whether the sidecar uses it,
and the check that the user manager can enforce memory limits."""

from __future__ import annotations

import os
import stat
import tempfile
import unittest
from pathlib import Path

from strata_sidecar import scope


def executable(directory: Path, name: str, body: str) -> str:
    path = directory / name
    path.write_text(f"#!/bin/sh\n{body}\n")
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return str(path)


class ChooseTest(unittest.TestCase):
    def setUp(self) -> None:
        self._dir = tempfile.TemporaryDirectory()
        self.dir = Path(self._dir.name)
        self.addCleanup(self._dir.cleanup)

    def test_without_a_launcher_claude_runs_itself(self) -> None:
        self.assertEqual(scope.choose(None, "/bin/claude"), "/bin/claude")
        self.assertIsNone(scope.choose(None, None))

    def test_a_working_launcher_is_used(self) -> None:
        # The probe is `launcher -v`, named "probe".
        seen = self.dir / "seen"
        launcher = executable(self.dir, "launcher", f'echo "$STRATA_AGENT $*" > {seen}; echo 2.1.0')
        with self.assertLogs("strata_sidecar.scope", "INFO"):
            self.assertEqual(scope.choose(launcher, "/bin/claude"), launcher)
        self.assertEqual(seen.read_text().strip(), "probe -v")

    def test_a_failing_launcher_falls_back_to_claude(self) -> None:
        # No user manager to talk to, say: agents still start, as before.
        launcher = executable(self.dir, "launcher", "echo 'Failed to connect to bus' >&2; exit 1")
        with self.assertLogs("strata_sidecar.scope", "WARNING") as logs:
            self.assertEqual(scope.choose(launcher, "/bin/claude"), "/bin/claude")
        self.assertIn("Failed to connect to bus", "\n".join(logs.output))
        missing = str(self.dir / "missing")
        with self.assertLogs("strata_sidecar.scope", "WARNING"):
            self.assertIsNone(scope.choose(missing, None))


class DelegationTest(unittest.TestCase):
    def test_the_user_managers_cgroup(self) -> None:
        own = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/strata-sidecar.service\n"
        self.assertEqual(
            scope.manager_cgroup(own),
            Path("/sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service"),
        )
        self.assertIsNone(scope.manager_cgroup("0::/system.slice/foo.service\n"))

    def test_memory_in_subtree_control(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            control = root / "cgroup.subtree_control"
            control.write_text("cpu io memory pids\n")
            self.assertTrue(scope.memory_delegated("", root))
            control.write_text("cpu pids\n")
            self.assertFalse(scope.memory_delegated("", root))
            os.remove(control)
            self.assertIsNone(scope.memory_delegated("", root))
        self.assertIsNone(scope.memory_delegated("0::/init.scope\n"))

    def test_unit_names(self) -> None:
        self.assertEqual(scope.unit_name("f1de1d60"), "f1de1d60")
        self.assertEqual(scope.unit_name("a b/c"), "a_b_c")
        self.assertEqual(scope.unit_name(""), "misc")


if __name__ == "__main__":
    unittest.main()
