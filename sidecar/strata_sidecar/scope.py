"""The launcher that runs each Claude Code in a scope of its own.

home-manager (nix/hm/agents.nix) builds a launcher that moves itself into a
transient scope in `strata-agents.slice`, with the agents' memory limits,
and then execs `claude`. An agent's claude, its MCP servers and everything
its tools start then live in that scope rather than in
strata-sidecar.service's cgroup, so a runaway tool is killed within its
agent's limit while the sidecar and the other agents carry on.

The sidecar sets `STRATA_AGENT` in each Claude Code's environment, which the
launcher uses to name the scope.
"""

from __future__ import annotations

import logging
import os
import re
import subprocess
from pathlib import Path

log = logging.getLogger(__name__)

# The variable the launcher names each scope after.
AGENT = "STRATA_AGENT"

# What the probe may take: starting a scope and `claude -v`.
PROBE_TIMEOUT = 30.0

CGROUP_ROOT = Path("/sys/fs/cgroup")


def unit_name(name: str) -> str:
    """`name` as the launcher may put it in a unit name: what systemd
    accepts, and short."""
    return re.sub(r"[^A-Za-z0-9_.-]", "_", name)[:32] or "misc"


def works(launcher: str) -> bool:
    """Whether `launcher` can start a scope and run Claude Code in it: runs
    `launcher -v` once, the call the SDK's own version check makes."""
    try:
        done = subprocess.run(
            [launcher, "-v"],
            env={**os.environ, AGENT: "probe"},
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=PROBE_TIMEOUT,
            check=False,
        )
    except (OSError, subprocess.SubprocessError) as err:
        log.warning("the agent launcher %s cannot run: %s", launcher, err)
        return False
    if done.returncode != 0:
        output = (done.stderr or done.stdout).decode(errors="replace").strip()
        log.warning(
            "the agent launcher %s failed (exit %d): %s", launcher, done.returncode, output
        )
        return False
    return True


def manager_cgroup(own: str) -> Path | None:
    """The user manager's cgroup (`…/user@1000.service`), from this
    process's `/proc/self/cgroup` line, or None outside one."""
    _, _, path = own.strip().partition("::")
    parts = [part for part in path.split("/") if part]
    for i in reversed(range(len(parts))):
        if re.fullmatch(r"user@\d+\.service", parts[i]):
            return CGROUP_ROOT.joinpath(*parts[: i + 1])
    return None


def memory_delegated(own: str | None = None, root: Path | None = None) -> bool | None:
    """Whether the user manager may set memory limits on the units it
    starts: the memory controller is enabled below its cgroup. None when
    that cannot be told (not under a user manager, no cgroup v2)."""
    try:
        if own is None:
            own = Path("/proc/self/cgroup").read_text()
        manager = manager_cgroup(own) if root is None else root
        if manager is None:
            return None
        controllers = (manager / "cgroup.subtree_control").read_text().split()
    except OSError:
        return None
    return "memory" in controllers


def choose(launcher: str | None, claude: str | None) -> str | None:
    """The executable the sidecar runs Claude Code with: the launcher when
    it works, otherwise `claude` itself (None: the SDK finds it)."""
    if launcher is None:
        return claude
    if not works(launcher):
        log.warning(
            "running agents without their own scopes: a runaway tool can take the agent host down"
        )
        return claude
    if memory_delegated() is False:
        log.warning(
            "the user manager has no memory controller delegated to it, so agents' "
            "memory limits are not enforced (see docs/agents.md, Memory limits)"
        )
    log.info("agents run in scopes of their own, through %s", launcher)
    return launcher
