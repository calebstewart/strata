// The scratch panel's terminal item (nix/qmltermwidget.nix), as
// shell/scratch/ScratchPanel.qml uses it: the plugin loads on this Qt, runs
// a program on a pty, takes the palette's colour scheme, and with
// setBackgroundOpacity(0) paints no background of its own.
import QtQuick
import QtTest
import QMLTermWidget

Item {
    id: root

    property bool finished: false

    width: 640
    height: 320

    // What is behind the terminal, in a colour no scheme has.
    Rectangle {
        anchors.fill: parent
        color: "#ff0000"
    }

    QMLTermWidget {
        id: terminal

        anchors.fill: parent
        colorScheme: "Strata"

        session: QMLTermSession {
            id: session

            shellProgram: "sh"
            shellProgramArgs: ["./probe.sh"]
            onFinished: root.finished = true
        }
    }

    TestCase {
        name: "ScratchTerminal"
        when: windowShown

        function test_1_the_palette_scheme_is_found() {
            verify(terminal.availableColorSchemes.indexOf("Strata") >= 0, "schemes: " + terminal.availableColorSchemes);
            compare(terminal.colorScheme, "Strata");
        }

        function test_2_the_background_is_the_panels() {
            // Bottom right, where no text is.
            const x = root.width - 4;
            const y = root.height - 4;
            const behind = () => Qt.colorEqual(grabImage(root).pixel(x, y), "#ff0000");
            tryVerify(() => !behind(), 5000, "the scheme's background by default");
            terminal.setBackgroundOpacity(0);
            tryVerify(behind, 5000, "clear when asked");
        }

        function test_3_a_program_runs_and_ends() {
            session.startShellProgram();
            tryVerify(() => root.finished, 10000);
        }
    }
}
