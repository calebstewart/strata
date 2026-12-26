# The scratch panel's terminal item (nix/qmltermwidget.nix, for
# `programs.strata.scratch.backend = "panel"`) under qmltestrunner,
# offscreen: the plugin loads on this Qt, runs a program on a pty with the
# TERM strata gives it, finds the colour scheme generated from the palette
# where a shell with the panel puts it, and paints a clear background when
# asked, and keeps its text across the 0×0 window of a reshow
# (scratch-reshow.qml). No window opens, no Quickshell and no tmux run: the panel itself
# (shell/scratch/ScratchPanel.qml) is a layer surface, which nothing
# offscreen can map.
{
  pkgs,
  shell,
  qmltermwidget,
}:
let
  panelShell = shell.override {
    scratchPanel = {
      plugin = qmltermwidget;
      tmux = [ "tmux" ];
    };
  };
  dir = "${panelShell}/share/strata/shell";
in
pkgs.runCommand "strata-scratch-terminal-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    FONTCONFIG_FILE = pkgs.makeFontsConf {
      fontDirectories = [ pkgs.jetbrains-mono ];
    };
  }
  ''
    export HOME=$TMPDIR
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins

    # What the shell's pragmas set (nix/shell.nix), read back from it.
    pragma() {
      sed -n "s|^//@ pragma Env $1 = ||p" ${dir}/shell.qml
    }
    test -n "$(pragma QML_IMPORT_PATH)" && test -n "$(pragma COLORSCHEMES_DIR)" || {
      echo "shell.qml lost its pragmas for the scratch panel"
      exit 1
    }
    export QML_IMPORT_PATH=$(pragma QML_IMPORT_PATH):${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export COLORSCHEMES_DIR=$(pragma COLORSCHEMES_DIR)
    grep -q 'readonly property bool scratchPanel: true' ${dir}/ShellConfig.qml

    mkdir -p t/tests
    cp ${./scratch-terminal.qml} t/tests/tst_scratch_terminal.qml
    # The panel's own TerminalArea, and a terminal in it shown again.
    cp ${dir}/scratch/TerminalArea.qml t/tests/
    cp ${./scratch-reshow.qml} t/tests/tst_scratch_reshow.qml
    printf 'printf %%s "$TERM" > term.txt\n' > probe.sh
    printf 'for i in 1 2 3 4 5 6 7 8 9 10 11 12; do echo "line $i"; done\nexec sleep 60\n' > lines.sh
    qmltestrunner -input t/tests
    test "$(cat term.txt)" = xterm-256color || {
      echo "the terminal's TERM is '$(cat term.txt)', not xterm-256color"
      exit 1
    }
    touch $out
  ''
