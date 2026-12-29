# strata-sidecar: the agent host, which runs strata's hosted Claude Code
# agents through the Agent SDK (sidecar/).
#
# Python rather than TypeScript because nixpkgs already packages the Python
# Agent SDK (python3Packages.claude-agent-sdk, built from source and in the
# binary cache), so this is a plain buildPythonApplication with no vendored
# dependency tree to hash. The TypeScript SDK would need an npm lock file and
# hash kept in this repo, and it ships Claude Code itself as a per-platform
# optional dependency.
#
# The SDK runs the Claude Code CLI, which is not part of this package
# (nixpkgs' claude-code is unfree): the home-manager module passes
# programs.claude-code's package with --claude, or the sidecar finds `claude`
# on PATH. The tests use a fake backend and never start it.
{
  lib,
  python3Packages,
}:
python3Packages.buildPythonApplication {
  pname = "strata-sidecar";
  version = "0.1.0";
  pyproject = true;

  src = lib.fileset.toSource {
    root = ../sidecar;
    fileset = lib.fileset.unions [
      ../sidecar/pyproject.toml
      ../sidecar/strata_sidecar
      ../sidecar/tests
    ];
  };

  build-system = [ python3Packages.hatchling ];
  dependencies = [ python3Packages.claude-agent-sdk ];

  nativeCheckInputs = [ python3Packages.unittestCheckHook ];
  pythonImportsCheck = [
    "strata_sidecar.main"
    "strata_sidecar.claude"
  ];

  meta = {
    description = "Agent host for strata: runs hosted Claude Code agents through the Agent SDK";
    homepage = "https://github.com/calebstewart/strata";
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
    mainProgram = "strata-sidecar";
  };
}
