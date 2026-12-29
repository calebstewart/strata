# strata

A Hyprland desktop: `crates/` (Rust: strata-core, the `strata` CLI,
strata-lockd, strata-remote, strata-ipc, and what other desktops can share:
strata-agents and strata-base, which also build on macOS; and
strata-core-macos, the macOS daemon, tracked in #601), `shell/` (Quickshell QML),
`macos/` (Strata.app, the macOS surfaces, in Swift),
`sidecar/` (the Python agent host), `nix/` (packages, the home-manager and
NixOS modules, the tests under `nix/tests/`), `docs/` and `site/` (the docs
site).

## Environment

- Rust and the sidecar's Python come from the dev shell:
  `nix develop -c cargo nextest run …`, `nix develop -c python …` (or work
  inside `nix develop`).
- Flakes see only files git knows about: `git add` new files before any
  `nix build` or `nix flake check`.
- Format with `nix fmt` (nixfmt and rustfmt).

## Testing

Test what you changed while you iterate, and run the full gate once, at
the end. The full gate costs minutes. `nix flake check` alone spends about
30 s evaluating the home-manager checks before it builds anything. The
targeted tests take seconds.

Run Rust tests with `cargo nextest run`, not `cargo test`. Nextest runs each
test in its own process. The same tests in libtest's one process spend most
of their time in the kernel: strata-core's take about 21 s there and about
5 s under nextest. `cargo test` still works and runs the same tests.

### While iterating

`nix run .#affected` lists the targeted tests for everything changed since
origin/main (committed, staged, unstaged and untracked), and
`nix run .#affected -- --run` runs them. `--files <path>…` asks about given
paths instead. It reads the mapping from the tree (nix/affected.py), so new
tests are picked up without editing it. By hand, the same thing is:

| Changed | Run | Takes |
|---|---|---|
| `crates/<c>/src/<module>/…` | `cargo nextest run --workspace <module>::` (the top-level module) | a few seconds after the build |
| `crates/strata-agents/…` | `cargo nextest run --workspace -E 'package(strata-agents)'` (most of its tests are in `tests.rs`) | about 10 s after the build |
| strata-ipc, strata-base, Cargo.toml, Cargo.lock | `cargo nextest run --workspace` | about 10 s after the build |
| `shell/…/Foo.qml` or `.js` | `nix build --no-link -L .#checks.x86_64-linux.<check>` for each `nix/tests/*.nix` wrapper that copies Foo, plus `qml-tokens` | 1–20 s |
| `nix/tests/<t>.qml` | `.#checks.x86_64-linux.<t>` | 1–20 s |
| `sidecar/strata_sidecar/<m>.py` | `cd sidecar && python -m unittest tests.test_<m>` | under 2 s |
| `nix/hm-module.nix`, `nix/hm/*` | `.#checks.x86_64-linux.hm-lua` (and `hm-hyprlang` for the Hyprland config) | about 25 s, mostly evaluation |
| `nix/nixos-module.nix` | `.#checks.x86_64-linux.nixos-module` | seconds |
| `docs/`, `site/`, `README.md` | `.#checks.x86_64-linux.docs-site` | about 10 s |

No check loads `shell/palette/Palette.qml`, or any other large QML file that no
`nix/tests/*.nix` wrapper copies. The `palette-*` checks test the palette's
`.js` files only (their header comments mention Palette.qml, but they do not
copy it), and `qml-tokens` only greps. A syntax or binding error in it passes
the whole gate and shows up only when Quickshell starts. Keep its logic in the
`.js` files and the QML a thin caller. After an edit, parse it:
`nix shell --inputs-from . nixpkgs#qt6.qtdeclarative -c qmlformat shell/palette/Palette.qml >/dev/null`
(exit 1 and the error on a parse failure; the output is discarded, so nothing
is reformatted).

Avoid these mid-loop:

- `nix flake check`.
- `nix build .#checks.x86_64-linux.strata-tests` to test Rust: it builds
  every test binary of the workspace's crates from scratch and runs all of
  them, over a minute. Use cargo.
- `--rebuild`, unless you are chasing a flake.
- An unfiltered run of every Rust test, when one module's tests answer the
  question.
- `-p <crate>`: cargo resolves features per selection, so it builds every
  dependency a second time (about a minute) beside the `--workspace` build
  the gate uses. Filter by test name instead.

A `nix build` of a check that already passed for this tree returns at once,
so rebuilding a check after an unrelated edit costs nothing.

### Before a PR: the full gate

```sh
nix fmt
nix develop -c cargo clippy --all-targets -- -D warnings
nix develop -c cargo nextest run --workspace
nix flake check --keep-going
```

`--keep-going`: plain `nix flake check` stops at the first failed check and
hides the rest.

After a Rust edit the check takes about 105 s: the `strata` package and
the `strata-tests` check each compile the workspace's crates on top of
dependencies built once (`.#strata.deps`, `.#checks.x86_64-linux.strata-tests.deps`).
A change to `Cargo.lock` or to any `Cargo.toml` rebuilds those first, so
the next full check is cold: about 215 s.

### CI

`.github/workflows/ci.yml` runs the same gate on every push to main, and
by hand (`workflow_dispatch`) on any branch, on GitHub's `ubuntu-latest`
runners. It does not run on pull requests: the local gate above is what
stands before a PR. The jobs:

- `flake`: `nix flake check --keep-going`. That covers `nix fmt` (the
  `formatting` check) and the Rust tests (`strata-tests`).
- `rust`: `cargo clippy --all-targets -- -D warnings`, then
  `cargo nextest run --workspace`. A clippy warning fails the gate.

Store paths are cached at https://calebstewart.cachix.org (public; pushes
use the `CACHIX_AUTH_TOKEN` repository secret). A check whose inputs did
not change is fetched, not rebuilt, and a rerun reuses what passed. A change
under `crates/` compiles only the workspace's crates, in `strata` and in
`strata-tests`: their dependency derivations are in the cache too, until
`Cargo.lock` or a `Cargo.toml` changes. Cargo's `target/` is in the Actions
cache, saved from main only.

It has no path filters, so each commit on main gets a result, and no
concurrency group, so no run on main is cancelled. Since it no longer runs
on pull requests, a ruleset for main must not require `flake` or `rust`: a
required check that never reports blocks the merge. The docs
workflow (`pages.yml`) keeps its filters: it only deploys, from main.

The `conversation` and `design-page` checks are built first, each alone,
and tried twice; a "… check retried" warning on the run means a first
attempt failed. No other check is retried.

### Flaky under load

A full check builds many derivations at once, and several sessions often run
one at the same time. A few timing-sensitive tests can fail then and pass
alone:

- the `conversation` QML check (scroll and follow);
- the `design-page` QML check (its waits of 3 s for a pick in the page;
  seen on a CI runner, in `test_7_text_index_edges`);
- `markup::tests::many_script_tags_stay_fast` and
  `messages::highlight::tests::hostile_input_is_quick` (time limits).

Nextest retries the two time-limit tests by name (`.config/nextest.toml`)
and reports one that then passed as FLAKY.

If one of these fails on a branch that does not touch it, rerun it alone:
`nix build -L .#checks.x86_64-linux.<name>`, or
`cargo nextest run --workspace <test>`. Then rerun the full check with
`--keep-going`, and call it a flake in the report. A failure in code you
changed is not a flake.

Tests that run a stand-in program they wrote themselves (a fake git, gh or
player) must write it with `test_support::write_executable`, never
`std::fs::write` plus a chmod. A file this process has open for writing
cannot be run (ETXTBSY) while a child another test thread forked still
holds that descriptor. That made the checkout-sync tests fail now and then.
