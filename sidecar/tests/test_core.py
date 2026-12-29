"""Where strata-core is found, on Linux and on macOS."""

from __future__ import annotations

import os
import unittest
from pathlib import Path
from unittest.mock import patch

from strata_sidecar.attachments import staging_dir
from strata_sidecar.core import socket_path


def on(platform: str, **env: str):
    return (
        patch("strata_sidecar.core.sys.platform", platform),
        patch.dict(os.environ, env, clear=True),
    )


class Paths(unittest.TestCase):
    def test_linux_uses_the_runtime_directory(self) -> None:
        platform, env = on("linux", XDG_RUNTIME_DIR="/run/user/1", HOME="/home/me")
        with platform, env:
            self.assertEqual(socket_path(), Path("/run/user/1/strata/core.sock"))
            self.assertEqual(staging_dir(), "/run/user/1/strata/attachments")

    def test_macos_uses_application_support(self) -> None:
        platform, env = on("darwin", XDG_RUNTIME_DIR="/run/user/1", HOME="/Users/me")
        directory = "/Users/me/Library/Application Support/strata"
        with platform, env:
            self.assertEqual(socket_path(), Path(directory, "core.sock"))
            self.assertEqual(staging_dir(), f"{directory}/attachments")

    def test_strata_socket_wins(self) -> None:
        for system in ("linux", "darwin"):
            platform, env = on(system, STRATA_SOCKET="/tmp/s", HOME="/h", XDG_RUNTIME_DIR="/r")
            with platform, env:
                self.assertEqual(socket_path(), Path("/tmp/s"))

    def test_nowhere_to_look(self) -> None:
        for system, unset in (("linux", "XDG_RUNTIME_DIR"), ("darwin", "HOME")):
            platform, env = on(system)
            with platform, env:
                self.assertIsNone(staging_dir())
                with self.assertRaisesRegex(RuntimeError, unset):
                    socket_path()


if __name__ == "__main__":
    unittest.main()
