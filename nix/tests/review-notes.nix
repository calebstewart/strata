# Review notes on diff lines (#239: shell/agents/DiffReview.qml and
# reviewnotes.js) under qmltestrunner, offscreen: no window opens, and no
# Quickshell runs. It checks how notes are placed on a diff, the line
# cursor and its range, the note editor and the calls it makes, the cards
# and the strip, and that merge asks once while notes wait. The diff and
# the notes are synthetic.
#
# StrataState and Reviews are stand-ins: StrataState answers agent.diff
# with the test's diff and records every call, Reviews records each action.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-review-notes-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    FONTCONFIG_FILE = pkgs.makeFontsConf {
      fontDirectories = [
        pkgs.inter
        pkgs.jetbrains-mono
      ];
    };
  }
  ''
    export HOME=$TMPDIR
    export QML_IMPORT_PATH=${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins
    mkdir -p t/agents t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cat > t/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property var parts: ({})
        // What agent.diff returns.
        property var diff: null
        // Every call but agent.diff: {method, params}.
        property var calls: []

        function call(method, params, done) {
            if (method === "agent.diff") {
                done(null, diff);
                return;
            }
            calls = calls.concat([{ method: method, params: params }]);
            if (done)
                done(null, null);
        }
    }
    QML
    cat > t/Reviews.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property var acted: []

        function busy(id) {
            return false;
        }

        function act(action, agent, done) {
            acted = acted.concat([action]);
            return true;
        }
    }
    QML
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton StrataState 1.0 StrataState.qml'
      echo 'singleton Reviews 1.0 Reviews.qml'
    } > t/qmldir
    cp ${shell}/share/strata/shell/agents/{DiffReview,ChatButton}.qml t/agents/
    cp ${shell}/share/strata/shell/agents/{syntax,reviewnotes}.js t/agents/
    cp ${./review-notes.qml} t/tests/tst_review_notes.qml
    qmltestrunner -input t/tests
    touch $out
  ''
