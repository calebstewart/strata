// A toast's icon: the notification's image, else its app icon (the sender's
// themed `app_icon`, else the icon of its desktop entry), else a glyph: the
// app's first letter. A tinted toast (agents, critical) shows its `glyph`
// in its `tint` instead, or, an agent's with no glyph, the agent mark
// (AgentMark: a robot head) in it. Strata's own (source `system`, which no
// D-Bus sender can claim) shows strata's mark.
//
// The image comes from strata-core as a `file://` URL to a file that was an
// image file when it arrived, or a small PNG `data:` URL (docs/protocol.md);
// nothing else is loaded from it. When a candidate fails to load, the next
// one is tried.
import Quickshell
import Quickshell.Widgets
import QtQuick
import ".."

ClippingRectangle {
    id: root

    required property var toast
    property color tint: Theme.text2
    property string glyph: ""
    property bool tinted: false
    readonly property bool own: !tinted && toast.source === "system"
    // An agent's: sent as its project ("<project> agents"), which is no
    // application, so no icon is looked up for it.
    readonly property bool agent: toast.source === "agent"
    readonly property bool robot: tinted && agent && glyph === ""

    // A desktop entry's icon is a themed name or an absolute path.
    function themed(name) {
        if (!name)
            return "";
        if (name.startsWith("/"))
            return "file://" + name;
        return Quickshell.iconPath(name, true);
    }

    readonly property var entry: {
        const id = toast.desktopEntry;
        if (agent)
            return null;
        const byId = id ? DesktopEntries.byId(id) : null;
        return byId ?? (toast.app ? DesktopEntries.heuristicLookup(toast.app) : null);
    }

    readonly property var candidates: {
        if (tinted || own)
            return [];
        const out = [];
        const image = toast.image ?? "";
        if (image.startsWith("file://") || image.startsWith("data:image/png;base64,"))
            out.push(image);
        out.push(themed(toast.appIcon), themed(entry?.icon));
        return out.filter(s => s.length > 0);
    }
    property int attempt: 0
    onCandidatesChanged: attempt = 0

    readonly property bool pictured: picture.status === Image.Ready

    radius: Theme.radiusRow
    color: pictured || own ? "transparent" : (tinted ? Qt.alpha(tint, 0.16) : Theme.surfaceHigh)

    Image {
        id: picture

        anchors.fill: parent
        source: root.candidates[root.attempt] ?? ""
        sourceSize.width: width
        sourceSize.height: height
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        smooth: true
        visible: root.pictured
        onStatusChanged: {
            if (status === Image.Error && root.attempt < root.candidates.length)
                root.attempt++;
        }
    }

    StrataMark {
        anchors.fill: parent
        visible: root.own
    }

    // In the middle three quarters of the tile.
    AgentMark {
        anchors.fill: parent
        anchors.margins: width / 8
        visible: root.robot
        color: root.tint
    }

    Text {
        anchors.centerIn: parent
        visible: !root.pictured && !root.own && !root.robot
        text: root.glyph || (root.toast.app ?? "?").charAt(0).toUpperCase() || "?"
        textFormat: Text.PlainText
        color: root.tint
        font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
    }
}
