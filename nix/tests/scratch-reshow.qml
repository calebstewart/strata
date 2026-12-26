// The scratch panel's terminal across a hide and a show (#476's panel,
// shell/scratch/TerminalArea.qml). A layer surface shown again starts at
// 0×0 until the compositor configures it. A terminal that followed it kept
// only its first glyph and drew nothing else until the next output. Here
// the area goes to 0×0 and back, as the window does, with the terminal in
// it sized as ScratchPanel.qml sizes it. The text must still be drawn
// afterwards.
import QtQuick
import QtTest
import QMLTermWidget

Item {
    id: root

    width: 640
    height: 320

    // What is behind the terminal, in a colour no scheme has.
    Rectangle {
        anchors.fill: parent
        color: "#ff0000"
    }

    // The window: what goes to 0×0 on show.
    Item {
        id: window

        width: root.width
        height: root.height

        TerminalArea {
            id: area

            anchors.fill: parent
            anchors.margins: 8

            QMLTermWidget {
                id: terminal

                width: area.keptWidth
                height: area.keptHeight
                colorScheme: "Strata"

                session: QMLTermSession {
                    id: session

                    shellProgram: "sh"
                    shellProgramArgs: ["./lines.sh"]
                }

                Component.onCompleted: setBackgroundOpacity(0)
            }
        }
    }

    TestCase {
        name: "ScratchReshow"
        when: windowShown

        // The pixels with text in the band of line `line` (from 0).
        function ink(line) {
            const image = grabImage(root);
            const h = terminal.fontMetrics.height;
            let n = 0;
            for (let y = 8 + line * h; y < 8 + (line + 1) * h; y++) {
                for (let x = 8; x < root.width - 8; x += 2) {
                    if (!Qt.colorEqual(image.pixel(x, y), "#ff0000"))
                        n++;
                }
            }
            return n;
        }

        function test_text_survives_a_zero_size_window() {
            session.startShellProgram();
            // lines.sh prints 12 lines; the last is line 11.
            tryVerify(() => ink(11) > 0, 10000, "the program's output is drawn");
            const lines = terminal.lines;
            const before = ink(11);

            // As Quickshell does on show: one side, then the other.
            window.width = 0;
            window.height = 0;
            window.width = root.width;
            window.height = root.height;

            compare(terminal.lines, lines, "the terminal kept its size");
            // Let it paint.
            wait(200);
            compare(ink(11), before, "the last line is still drawn");
        }
    }
}
