// The status peek's body (shell/PeekBody.qml): the coloured line must take
// the pointer although the strip is clipped below it; run by
// nix/tests/tab-strip.nix. The projects are synthetic.
import QtQuick
import QtTest
import ".."

Item {
    id: top

    width: 600
    height: 200

    PeekBody {
        id: body

        width: parent.width
        height: parent.height
    }

    TestCase {
        name: "PeekBody"
        when: windowShown

        function init() {
            StatusSegments.projects = [
                { id: 1, name: "a", color: 0, active: true, open: true },
                { id: 2, name: "b", color: 1, active: false, open: true }
            ];
            wait(50);
        }

        function test_lineIsHot() {
            compare(body.hotProject, "");
            // The line itself, above the clip.
            mouseMove(body, body.layout.projectX(1) + 5, Theme.statusLineHeight / 2);
            wait(50);
            compare(body.hotProject, "2");
            // A label below the line: the same.
            mouseMove(body, body.layout.projectX(0) + 5, Theme.statusLineHeight + 10);
            wait(50);
            compare(body.hotProject, "1");
            mouseMove(top, 300, 190);
            wait(50);
            compare(body.hotProject, "");
        }

        function test_lineThenClick() {
            let called = [];
            StrataState.handler = (n, a) => called.push(n + ":" + a.project);
            mouseClick(body, body.layout.projectX(1) + 5, Theme.statusLineHeight / 2);
            compare(called, ["project.open:2"]);
            mouseMove(top, 300, 190);
            wait(50);
        }
    }
}
