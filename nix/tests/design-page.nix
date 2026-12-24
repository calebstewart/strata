# A design's browser (shell/design/DesignPage.qml) under qmltestrunner,
# offscreen, with the viewer's QtWebEngine: no window opens and no
# Quickshell runs. It checks that a design reads no local file (outside
# the worktree or beside it), that nothing it stored survives Allow, and
# that two designs share no storage or channel (nix/tests/design-page.qml),
# and that the annotator anchors notes, finds them again after the design
# changed, and takes nothing from the page itself
# (nix/tests/design-annotator.qml), and that a click on the page's
# background dismisses the note card only when nothing in it would be
# lost (nix/tests/design-view.qml). The variables a page is given of the
# theme are those the agent's guidance lists, each from its Theme role
# (nix/tests/design-theme.qml).
#
# HOME and the XDG directories are an empty directory of their own, and
# after several designs came and went (one allowed, so its profile was
# replaced) nothing may be in it: off-the-record profiles keep nothing on
# disk, so designs never add to it. Allowed there, and listed with the
# rest: qmltestrunner's QML disk cache and fontconfig's cache, one per
# font directory, which any Qt program writes once and which no design
# adds to.
{
  pkgs,
  design,
  # sidecar/strata_sidecar/design.py: its THEME_VARIABLES must be the ones
  # the viewer defines.
  guidance,
}:
pkgs.runCommand "strata-design-page-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    # The build sandbox has no user namespaces for Chromium's own sandbox.
    QTWEBENGINE_DISABLE_SANDBOX = "1";
    QTWEBENGINE_CHROMIUM_FLAGS = "--disable-gpu";
    FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.inter ]; };
  }
  ''
    # Empty, and it must stay so (see the end).
    home=$TMPDIR/home
    mkdir "$home"
    export HOME=$home XDG_CACHE_HOME=$home/cache XDG_DATA_HOME=$home/data \
      XDG_CONFIG_HOME=$home/config XDG_RUNTIME_DIR=$TMPDIR/run
    mkdir -p -m 700 "$XDG_RUNTIME_DIR"
    export QML_IMPORT_PATH=${
      pkgs.lib.makeSearchPath pkgs.qt6.qtbase.qtQmlPrefix [
        pkgs.qt6.qtdeclarative
        pkgs.qt6.qtwebengine
        pkgs.qt6.qtwebchannel
      ]
    }
    export QT_PLUGIN_PATH=${
      pkgs.lib.makeSearchPath pkgs.qt6.qtbase.qtPluginPrefix [
        pkgs.qt6.qtbase
        pkgs.qt6.qtwebengine
      ]
    }

    # <root>/secret.txt, outside the worktree <root>/wt.
    root=$TMPDIR/root
    dir=$root/wt/.strata/design
    mkdir -p "$dir" t/design t/tests
    echo top-secret > "$root/secret.txt"
    cp ${./design-page}/* "$dir/"

    cp ${design}/share/strata/design/{DesignPage,DesignTheme,DesignView,NoteCard,DesignButton}.qml ${design}/share/strata/design/annotator.js t/design/
    # The generated Theme, as a plain QtObject (Quickshell is not here).
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${design}/share/strata/design/Theme.qml > t/design/Theme.qml
    # DesignView's company, stood in for: StrataState answers every call
    # with an error and keeps a list of them (`calls`),
    # DesignConfig names realpath, and Quickshell.Io's Process "resolves"
    # the worktree and file it is given as they are (the test's are real
    # paths already); FileView watches nothing.
    cat > t/design/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick
    QtObject {
        property var calls: []
        function call(method, params, done) {
            calls = calls.concat([{ method, params }]);
            if (done)
                done({ message: "no strata-core in the test" });
        }
    }
    QML
    cat > t/design/DesignConfig.qml <<'QML'
    pragma Singleton
    import QtQuick
    QtObject {
        readonly property string realpath: "realpath"
    }
    QML
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton StrataState 1.0 StrataState.qml'
      echo 'singleton DesignConfig 1.0 DesignConfig.qml'
    } > t/design/qmldir
    mkdir -p t/imports/Quickshell/Io
    cat > t/imports/Quickshell/Io/Process.qml <<'QML'
    import QtQuick
    QtObject {
        property var command: []
        property bool running: false
        property QtObject stdout: null
        onRunningChanged: if (running)
            Qt.callLater(() => {
                stdout.text = command.slice(3).join("\n") + "\n";
                running = false;
                stdout.streamFinished();
            })
    }
    QML
    cat > t/imports/Quickshell/Io/StdioCollector.qml <<'QML'
    import QtQuick
    QtObject {
        property string text: ""
        signal streamFinished
    }
    QML
    cat > t/imports/Quickshell/Io/FileView.qml <<'QML'
    import QtQuick
    QtObject {
        property string path: ""
        property bool watchChanges: false
        property bool preload: true
        property bool printErrors: true
        signal fileChanged
    }
    QML
    {
      echo 'module Quickshell.Io'
      echo 'Process 1.0 Process.qml'
      echo 'StdioCollector 1.0 StdioCollector.qml'
      echo 'FileView 1.0 FileView.qml'
    } > t/imports/Quickshell/Io/qmldir
    export QML_IMPORT_PATH=$PWD/t/imports:$QML_IMPORT_PATH
    # The guidance's variable names, as a QML array; an empty list fails.
    names=$(sed -n '/^THEME_VARIABLES = \[/,/^\]/p' ${guidance} | grep -o '"--strata-[a-z0-9-]*"' | paste -sd, -)
    [ -n "$names" ] || { echo "no THEME_VARIABLES in design.py"; exit 1; }
    sed "s|@DESIGN_DIR@|$dir|" ${./design-page.qml} > t/tests/tst_design_page.qml
    sed "s|@DESIGN_DIR@|$dir|" ${./design-annotator.qml} > t/tests/tst_design_annotator.qml
    sed "s|@DESIGN_DIR@|$dir|" ${./design-view.qml} > t/tests/tst_design_view.qml
    sed "s|@THEME_VARIABLES@|[$names]|" ${./design-theme.qml} > t/tests/tst_design_theme.qml
    qmltestrunner -input t/tests

    echo "written under HOME and the XDG directories:"
    (cd "$home" && find . -mindepth 1 | sort)
    written=$(cd "$home" && find . -mindepth 1 -type f \
      ! -path "./cache/qmltestrunner/qmlcache/*" \
      ! -path "./cache/fontconfig/*" | sort)
    if [ -n "$written" ]; then
      echo "designs wrote to disk:"
      echo "$written"
      exit 1
    fi
    touch $out
  ''
