# QMLTermWidget 2.0: a terminal as a Qt Quick item, for the scratch panel
# (shell/scratch/ScratchPanel.qml, `programs.strata.scratch.backend =
# "panel"`). It is the QML port of qtermwidget (the Konsole code lxqt
# packages as a QWidget): its display is a QQuickPaintedItem, so the shell
# holds it in a GlassPanel like any other item.
#
# nixpkgs carries only the Qt 5 build of 2022 (libsForQt5.qmltermwidget);
# 2.0, on Qt 6, is what cool-retro-term 2.0 uses. Built against the `qt6`
# given here, which must be Quickshell's: the shell loads it as a plugin.
#
# Three changes to the source:
#
#   - `setBackgroundOpacity`, callable from QML. The display has an opacity
#     for its background (0: only the text is painted, and the glass behind
#     shows), but only C++ could set it.
#   - TERM is xterm-256color, not xterm: the display draws 256 and 24-bit
#     colours, and tmux asks the outer TERM what it may send. (Each session
#     sets it in the host process's own environment, so in the shell's.)
#   - COLORSCHEMES_DIR is kept when already set. The plugin points it at
#     its own colour schemes as it loads; the shell points it at the one
#     generated from the palette (nix/shell.nix).
{
  lib,
  stdenv,
  fetchFromGitHub,
  qt6,
}:
stdenv.mkDerivation {
  pname = "qmltermwidget";
  version = "2.0-unstable-2026-05-31";

  src = fetchFromGitHub {
    owner = "Swordfish90";
    repo = "qmltermwidget";
    rev = "8913504fa2ebd220ebe7c680c32954e1b3c035c5";
    hash = "sha256-Tm4ABLH4dquCNyee8vrlWN5S5ehtZBFU2rseW6IA/dw=";
  };

  nativeBuildInputs = [ qt6.qmake ];
  buildInputs = [
    qt6.qtbase
    qt6.qtdeclarative
  ];

  # --replace-fail throughout: a source that moved one of these lines fails
  # the build, rather than shipping a terminal that is opaque or unthemed.
  postPatch = ''
    substituteInPlace qmltermwidget.pro \
      --replace-fail '$$[QT_INSTALL_QML]' '$$PREFIX/${qt6.qtbase.qtQmlPrefix}'
    substituteInPlace lib/TerminalDisplay.h \
      --replace-fail 'void setOpacity(qreal opacity);' \
        'void setOpacity(qreal opacity);
    Q_INVOKABLE void setBackgroundOpacity(qreal opacity) { setOpacity(opacity); update(); }'
    substituteInPlace lib/ksession.cpp \
      --replace-fail 'setenv("TERM", "xterm", 1);' 'setenv("TERM", "xterm-256color", 1);'
    substituteInPlace src/qmltermwidget_plugin.cpp \
      --replace-fail 'setenv("COLORSCHEMES_DIR",cs.toUtf8().constData(),1);' \
        'setenv("COLORSCHEMES_DIR",cs.toUtf8().constData(),0);'
  '';

  # A plugin, not a program: nothing to wrap.
  dontWrapQtApps = true;

  meta = {
    description = "QML port of qtermwidget, a terminal as a Qt Quick item";
    homepage = "https://github.com/Swordfish90/qmltermwidget";
    license = lib.licenses.gpl2Plus;
    platforms = lib.platforms.linux;
  };
}
