"""strata-affected: the smallest set of tests for what changed.

`nix run .#affected` lists the targeted tests for the files changed since
the merge base with origin/main (committed, staged, unstaged and
untracked), and `--run` runs them. It is for iterating: a filtered
`cargo nextest run`, one sidecar test module, the offscreen QML checks that copy a
changed file. The full gate (CLAUDE.md, "Testing") still runs once before a
PR, and catches anything this misses.

The mapping is read from the tree, so it follows new tests without being
kept up to date by hand:

- crates/<c>/src/<m>/... -> `cargo nextest run --workspace` with the
  filterset `package(<c>) & test(/^<m>::/)`. The top-level
  module, not the file's: attention/turns.rs is tested with attention.
  A crate root, Cargo.toml, build.rs or strata-agents (most of its tests are
  in one tests.rs) -> that crate. strata-ipc or strata-base -> the workspace.
- shell/... -> each nix/tests/*.nix wrapper that names the file (its
  directory and its stem), and qml-tokens.
- nix/tests/<t>.qml or .nix -> the checks built from it, by flake.nix.
- any path a check in flake.nix names (`./sidecar/strata_sidecar/design.py`
  for design-page, `./shell` for qml-tokens) -> that check.
- sidecar/... -> `python -m unittest tests.test_<module>` (all of them for
  shared files).
- nix/... modules -> hm-lua and the like; docs/, site/ -> docs-site.

Anything left over is reported as covered only by the full gate.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

FULL_GATE = [
    "nix fmt",
    "cargo clippy --all-targets -- -D warnings",
    "cargo nextest run --workspace",
    "nix flake check --keep-going",
]

# Files under sidecar/strata_sidecar whose tests are everywhere.
SIDECAR_SHARED = {"__init__.py", "__main__.py", "backend.py", "core.py", "main.py"}


def git(root, *args):
    return subprocess.run(
        ["git", "-C", str(root), *args], capture_output=True, text=True, check=True
    ).stdout


def changed_files(root, base):
    """(changed paths, deleted paths, untracked paths, the base commit)."""
    merge_base = None
    for ref in [base] if base else ["origin/main", "main"]:
        try:
            merge_base = git(root, "merge-base", ref, "HEAD").strip()
            break
        except subprocess.CalledProcessError:
            continue
    if merge_base is None:
        sys.exit(f"strata-affected: no merge base with {base or 'origin/main or main'}")
    changed, deleted = set(), set()
    for line in git(root, "diff", "--name-status", "-M", merge_base).splitlines():
        status, *paths = line.split("\t")
        if status.startswith("D"):
            deleted.add(paths[0])
        elif status.startswith("R"):
            deleted.add(paths[0])
            changed.add(paths[1])
        else:
            changed.add(paths[-1])
    untracked = set(git(root, "ls-files", "--others", "--exclude-standard").splitlines())
    return changed | untracked, deleted, untracked, merge_base


def flake_checks(root):
    """Each check's attribute name and the text of its definition in flake.nix."""
    text = (root / "flake.nix").read_text()
    # From the `checks` output to `devShells`, whatever function makes them.
    body = re.search(r"^ {6}checks = .*?^ {6}devShells = ", text, re.M | re.S)
    if body is None:
        sys.exit("strata-affected: cannot find the checks in flake.nix")
    body = body.group()
    blocks = {}
    # A check is `name = ...` at the checks attrset's indentation, up to the
    # next one.
    matches = list(re.finditer(r"^ {10}([a-z][a-z0-9-]*) =", body, re.M))
    for m, nxt in zip(matches, matches[1:] + [None]):
        blocks[m.group(1)] = body[m.start() : nxt.start() if nxt else len(body)]
    return blocks


def wrapper_checks(blocks):
    """nix/tests/<w>.nix -> the checks importing it (hm.nix is two)."""
    out = {}
    for name, block in blocks.items():
        for w in re.findall(r"\./nix/tests/([a-z0-9-]+)\.nix", block):
            out.setdefault(w, []).append(name)
    return out


def words(text):
    return set(re.findall(r"[A-Za-z0-9_-]+", text))


class Plan:
    def __init__(self):
        self.cargo = {}  # crate -> set of filters; empty set = whole crate
        self.workspace = False
        self.python = set()  # unittest modules; "" = all
        self.checks = set()
        self.notes = []
        self.uncovered = []

    def crate(self, name, module=None):
        filters = self.cargo.setdefault(name, set())
        if module is None:
            filters.add(None)
        else:
            filters.add(f"{module}::")


def plan_for(root, changed, deleted):
    blocks = flake_checks(root)
    by_wrapper = wrapper_checks(blocks)
    wrappers = {
        p.stem: p.read_text() for p in sorted((root / "nix/tests").glob("*.nix"))
    }
    # Only the offscreen QML wrappers: hm.nix names many shell files in its
    # comments, and costs far more.
    wrapper_words = {
        stem: words(text) for stem, text in wrappers.items() if "qmltestrunner" in text
    }
    qml_checks = sorted(
        {c for stem, text in wrappers.items() if "qmltestrunner" in text for c in by_wrapper.get(stem, [])}
    )
    sidecar_tests = {p.stem for p in (root / "sidecar/tests").glob("test_*.py")}
    plan = Plan()

    def checks_naming(path):
        """Checks whose definition in flake.nix names the path or a parent."""
        found = set()
        for name, block in blocks.items():
            for ref in re.findall(r"\./([A-Za-z0-9_./-]+)", block):
                ref = ref.rstrip("./;}")
                if ref.startswith("nix/tests/"):
                    continue
                if path == ref or path.startswith(ref + "/"):
                    found.add(name)
        return found

    for path in sorted(changed | deleted):
        parts = path.split("/")
        hits = checks_naming(path)
        plan.checks |= hits
        covered = bool(hits)

        if path in ("Cargo.toml", "Cargo.lock", ".config/nextest.toml") or path.startswith(
            ("crates/strata-ipc/", "crates/strata-base/")
        ):
            plan.workspace = True
            covered = True
        elif parts[0] == "crates" and len(parts) > 2:
            crate = parts[1]
            if parts[2] == "src" and len(parts) > 3:
                top = parts[3]
                # strata-agents: most of its tests are the whole crate's, in tests.rs.
                if top in ("main.rs", "lib.rs") or crate == "strata-agents":
                    plan.crate(crate)
                else:
                    plan.crate(crate, top.removesuffix(".rs"))
            else:
                plan.crate(crate)
            covered = True
            if path in deleted:
                plan.checks.add("docs-site")  # docs may link to it

        elif parts[0] == "shell":
            rel = parts[1:]
            stem = Path(path).stem
            dirs = rel[:-1]
            tested = False
            for w, ws in wrapper_words.items():
                if stem in ws and all(d in ws for d in dirs):
                    plan.checks.update(by_wrapper.get(w, []))
                    tested = True
            if not tested and path.endswith((".qml", ".js")):
                plan.notes.append(f"no offscreen test copies {path}: qml-tokens and the live shell are all that check it")
            if path in deleted:
                plan.checks.add("docs-site")
            covered = True

        elif path.startswith("nix/tests/"):
            name = parts[2] if len(parts) > 2 else ""
            stem = name.split(".")[0]
            if name.endswith(".nix") and stem in by_wrapper:
                plan.checks.update(by_wrapper[stem])
                covered = True
            else:
                # A test QML file or a helper directory: the wrappers that
                # copy it (`./conversation.qml`, `./design-page/...`).
                for w, text in wrappers.items():
                    if f"./{name}" in text or f"./{stem}/" in text or f"./{stem}." in text:
                        plan.checks.update(by_wrapper.get(w, []))
                        covered = True

        elif path == "nix/theme.nix":
            plan.checks.update(qml_checks + ["hm-lua", "docs-site"])
            covered = True
        elif path in ("nix/shell.nix", "nix/lock.nix", "nix/design.nix"):
            pkg = {"nix/shell.nix": "shell", "nix/lock.nix": "lock", "nix/design.nix": "design"}[path]
            for w, text in wrappers.items():
                if "${" + pkg + "}" in text:
                    plan.checks.update(by_wrapper.get(w, []))
            plan.checks.add("hm-lua")
            covered = True
        elif path == "nix/hm-module.nix" or path.startswith("nix/hm/"):
            plan.checks.add("hm-lua")
            if "hypr" in path or path == "nix/hm/keymap.nix":
                plan.checks.add("hm-hyprlang")
            covered = True
        elif path == "nix/media-roles.nix":
            # Media ducking's role sinks: the module writes them, the check runs them.
            plan.checks.update(["hm-lua", "media-ducking"])
            covered = True
        elif path in ("nix/unplug-guard.nix", "nix/unplug-guard.lua"):
            # The unplug guard: the module writes it, the check runs it.
            plan.checks.update(["hm-lua", "unplug-guard"])
            covered = True
        elif path == "nix/nixos-module.nix":
            plan.checks.add("nixos-module")
            covered = True
        elif path == "nix/package.nix":
            plan.checks.update(["strata", "strata-tests"])
            plan.notes.append(
                "nix/package.nix changed: strata is the release build and strata-tests every Rust test, each a few minutes with their dependencies rebuilt"
            )
            covered = True
        elif path in ("nix/sidecar.nix", "sidecar/pyproject.toml"):
            plan.checks.add("strata-sidecar")
            covered = True
        elif path == "nix/docs-site.nix" or parts[0] in ("docs", "site", "assets") or path == "README.md":
            plan.checks.add("docs-site")
            covered = True
        elif path == "nix/affected.py":
            plan.checks.add("affected")
            covered = True

        if parts[0] == "sidecar" and len(parts) > 2:
            name = Path(path).stem
            if parts[1] == "tests":
                if name in sidecar_tests:
                    plan.python.add(f"tests.{name}")
                elif path.endswith(".py"):
                    plan.python.add("")
                covered = True
            elif parts[1] == "strata_sidecar" and path.endswith(".py"):
                test = f"test_{name}"
                if parts[2] in SIDECAR_SHARED or test not in sidecar_tests:
                    plan.python.add("")
                else:
                    plan.python.add(f"tests.{test}")
                covered = True

        if path in ("flake.nix", "flake.lock"):
            plan.notes.append(f"{path} changed: every check may differ, run the full gate")
            covered = True
        if not covered:
            plan.uncovered.append(path)

    if "" in plan.python:
        plan.python = {""}
    return plan


def commands(plan, system):
    """[(kind, argv, cwd)]: cargo and python run in the dev shell."""
    out = []
    # Always --workspace, choosing tests with a filterset rather than -p:
    # cargo resolves features per selection, so `-p strata-core` builds every
    # dependency again (about a minute) beside the workspace build the gate
    # uses.
    if plan.workspace:
        out.append(("cargo", ["cargo", "nextest", "run", "--workspace"], "."))
    elif plan.cargo:
        parts = []
        for crate, filters in sorted(plan.cargo.items()):
            if None in filters:
                parts.append(f"package({crate})")
            else:
                tests = " | ".join(f"test(/^{m.removesuffix('::')}::/)" for m in sorted(filters))
                parts.append(f"package({crate}) & ({tests})" if len(filters) > 1 else f"package({crate}) & {tests}")
        expr = " | ".join(f"({p})" if len(parts) > 1 else p for p in parts)
        out.append(("cargo", ["cargo", "nextest", "run", "--workspace", "-E", expr], "."))
    if plan.python:
        mods = sorted(m for m in plan.python if m)
        out.append(("python", ["python", "-m", "unittest", *mods], "sidecar"))
    if plan.checks:
        attrs = [f".#checks.{system}.{c}" for c in sorted(plan.checks)]
        out.append(("nix", ["nix", "build", "--no-link", "-L", *attrs], "."))
    return out


def show(argv, cwd):
    import shlex

    cmd = shlex.join(argv)
    return cmd if cwd == "." else f"(cd {cwd} && {cmd})"


def main():
    ap = argparse.ArgumentParser(
        prog="strata-affected",
        description="List (or --run) the targeted tests for what changed since origin/main.",
    )
    ap.add_argument("--run", action="store_true", help="run them, not only list them")
    ap.add_argument("--base", help="compare with this ref (default: origin/main, else main)")
    ap.add_argument("--files", nargs="+", metavar="PATH", help="these paths instead of git's changes")
    ap.add_argument("--root", type=Path, help="the repository (default: the git top level)")
    ap.add_argument("--system", default=os.environ.get("STRATA_SYSTEM", "x86_64-linux"))
    args = ap.parse_args()

    root = args.root or Path(git(Path.cwd(), "rev-parse", "--show-toplevel").strip())
    if args.files:
        changed, deleted, untracked, base = set(args.files), set(), set(), None
    else:
        changed, deleted, untracked, base = changed_files(root, args.base)

    if not changed and not deleted:
        print("Nothing changed since the merge base: nothing to test.")
        return 0
    plan = plan_for(root, changed, deleted)
    cmds = commands(plan, args.system)

    where = f" since {base[:10]}" if base else ""
    print(f"{len(changed | deleted)} changed files{where}.")
    if cmds:
        print("\nTargeted tests:")
        for kind, argv, cwd in cmds:
            print(f"  {kind:<7}{show(argv, cwd)}")
    for note in plan.notes:
        print(f"\nNote: {note}")
    if untracked:
        print(f"\n{len(untracked)} untracked files: `git add` them, or nix builds cannot see them.")
    if plan.uncovered:
        print("\nOnly the full gate covers:")
        for path in plan.uncovered:
            print(f"  {path}")
    print("\nBefore the PR, the full gate: " + "; ".join(FULL_GATE))

    if not args.run:
        return 0
    in_dev_shell = shutil.which("cargo") is not None
    failed = []
    for kind, argv, cwd in cmds:
        if kind in ("cargo", "python") and not in_dev_shell:
            argv = ["nix", "develop", str(root), "-c", *argv]
        print(f"\n==> {show(argv, cwd)}", flush=True)
        if subprocess.run(argv, cwd=root / cwd).returncode != 0:
            failed.append(show(argv, cwd))
    if failed:
        print("\nFailed:\n  " + "\n  ".join(failed))
        return 1
    print("\nAll targeted tests passed (the full gate is still to run before the PR).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
