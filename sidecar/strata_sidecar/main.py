"""strata-sidecar: connects to strata-core, attaches as its agent host, and
runs the sessions it asks for. Reconnects whenever strata-core restarts; the
sessions keep running meanwhile."""

from __future__ import annotations

import argparse
import asyncio
import logging
import os
import signal
import sys
from pathlib import Path

from . import __version__, build
from .backend import Backend
from .core import Connection, ConnectionClosed, RpcError, socket_path
from .host import Host

log = logging.getLogger("strata_sidecar")

RETRY_MIN = 0.5
RETRY_MAX = 2.0


async def run(host: Host, path: Path, stop: asyncio.Event) -> None:
    """Stays attached to strata-core until `stop` is set."""
    delay = RETRY_MIN
    while not stop.is_set():
        try:
            core = await Connection.open(path, host.handlers)
        except OSError as err:
            log.debug("strata-core is not there yet (%s)", err)
        else:
            serving = asyncio.create_task(core.serve())
            try:
                await host.attach(core)
                log.info("attached to strata-core at %s", path)
                delay = RETRY_MIN
                stopping = asyncio.create_task(stop.wait())
                await asyncio.wait({serving, stopping}, return_when=asyncio.FIRST_COMPLETED)
                stopping.cancel()
                if not stop.is_set():
                    log.info("strata-core went away; reconnecting")
            except (RpcError, ConnectionClosed, OSError) as err:
                log.warning("cannot attach to strata-core: %s", err)
            finally:
                host.detach()
                core.close()
                await asyncio.gather(serving, return_exceptions=True)
        try:
            await asyncio.wait_for(stop.wait(), delay)
        except TimeoutError:
            pass
        delay = min(delay * 2, RETRY_MAX)


async def amain(backend: Backend, path: Path) -> None:
    this_build = build()
    log.info("build %s", this_build or "unknown (not run from the Nix store)")
    host = Host(backend, build=this_build)
    stop = asyncio.Event()
    loop = asyncio.get_running_loop()
    for sig in (signal.SIGTERM, signal.SIGINT):
        loop.add_signal_handler(sig, stop.set)
    try:
        await run(host, path, stop)
    finally:
        log.info("stopping %d session(s)", len(host.sessions))
        await host.stop_all()


def main() -> None:
    parser = argparse.ArgumentParser(
        prog="strata-sidecar",
        description="Runs strata's hosted Claude Code agents through the Agent SDK.",
    )
    parser.add_argument(
        "--claude",
        default=os.environ.get("STRATA_CLAUDE") or None,
        help="the Claude Code executable (default: $STRATA_CLAUDE, else the SDK finds `claude`)",
    )
    parser.add_argument(
        "--launcher",
        default=os.environ.get("STRATA_AGENT_LAUNCHER") or None,
        help=(
            "runs each Claude Code in a scope of its own, with the agents' memory limits "
            "(default: $STRATA_AGENT_LAUNCHER, else none); if it does not work, --claude is run"
        ),
    )
    parser.add_argument("--socket", type=Path, help="strata-core's socket (default: as `strata`)")
    parser.add_argument("--verbose", "-v", action="store_true", help="log debug messages")
    parser.add_argument("--version", "-V", action="version", version=f"strata-sidecar {__version__}")
    args = parser.parse_args()

    logging.basicConfig(
        level=logging.DEBUG if args.verbose else logging.INFO,
        # journald stamps every line already.
        format="%(levelname)s %(name)s: %(message)s",
        stream=sys.stderr,
    )
    try:
        path = args.socket or socket_path()
    except RuntimeError as err:
        parser.exit(1, f"strata-sidecar: {err}\n")

    # Imported here so --help and --version work without the SDK.
    from .claude import ClaudeBackend
    from .scope import choose, find_claude

    # Only with a launcher: without one the SDK looks for claude itself.
    claude = find_claude(args.claude) if args.launcher else args.claude
    launcher = choose(args.launcher, claude)
    asyncio.run(amain(ClaudeBackend(claude, launcher), path))
