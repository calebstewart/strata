# The lock screen's agenda (#377; shell/lock/LockAgenda.qml and
# lockagenda.js) under qmltestrunner, offscreen: what clean() keeps of
# calendar.lock's reply at each level, the rows, and what LockAgenda draws.
# Agenda.qml and LockConfig.qml are Quickshell singletons (a socket, the
# environment), so plain ones stand in for them. Also checks the lock
# package carries lockagenda.js, and that its `lockAgenda` override reaches
# LockConfig.qml.
{
  pkgs,
  lock,
}:
let
  titles = lock.override { lockAgenda = "titles"; };
in
pkgs.runCommand "strata-lock-agenda-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    FONTCONFIG_FILE = pkgs.makeFontsConf {
      fontDirectories = [ pkgs.inter ];
    };
  }
  ''
    export HOME=$TMPDIR
    export QML_IMPORT_PATH=${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins
    l=${lock}/share/strata/lock
    for f in Agenda.qml LockAgenda.qml lockagenda.js; do
      test -f "$l/$f" || { echo "the lock package lacks $f"; exit 1; }
    done
    grep -qF 'property string agenda: "off"' "$l/LockConfig.qml" \
      || { echo "the agenda is not off by default"; exit 1; }
    grep -qF 'property string agenda: "titles"' ${titles}/share/strata/lock/LockConfig.qml \
      || { echo "the agenda override does not reach LockConfig.qml"; exit 1; }
    mkdir -p t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      "$l/Theme.qml" > t/Theme.qml
    cp "$l/LockAgenda.qml" "$l/lockagenda.js" t/
    cat > t/Agenda.qml <<'QML'
    pragma Singleton
    import QtQuick
    QtObject {
        property int surfaces: 0
        property var events: []
        property var woke: []
        function resumed(wakes) { woke = woke.concat([wakes]); }
    }
    QML
    cat > t/LockConfig.qml <<'QML'
    pragma Singleton
    import QtQuick
    QtObject {
        property string agenda: "titles"
        property bool safeMode: false
    }
    QML
    printf 'singleton Theme 1.0 Theme.qml\nsingleton Agenda 1.0 Agenda.qml\nsingleton LockConfig 1.0 LockConfig.qml\nLockAgenda 1.0 LockAgenda.qml\n' > t/qmldir
    cp ${./lock-agenda.qml} t/tests/tst_lock_agenda.qml
    qmltestrunner -input t/tests
    touch $out
  ''
