// A hosted agent's model and permission mode as two small controls (#98):
//
//   [Opus 5.5] [Ask]
//
// In the status strip for a session, and on the + new tab for the agent
// about to start. A click on either asks for its menu (the window opens
// it: ModelMenu and ModeMenu entries in AgentWindow). While the mode lets
// Claude Code decide without asking (Bypass, Auto) it is shown in the
// warning colour.
//
// The labels and the lists the menus offer live here too, so the strip,
// the menus and the tests agree on them.
import QtQuick
import ".."

Row {
    id: root

    // The model (an alias or a full id; "" or null: Claude Code's default)
    // and the permission mode ("" or null: default).
    property var model: null
    property var mode: null

    signal modelClicked(Item chip)
    signal modeClicked(Item chip)

    // The modes, in the menu's order, and what each says.
    readonly property var modes: [
        {
            value: "default",
            label: "Ask",
            about: "Asks before every tool that needs permission."
        },
        {
            value: "acceptEdits",
            label: "Accept edits",
            about: "Edits in the worktree go ahead; anything else still asks."
        },
        {
            value: "plan",
            label: "Plan",
            about: "Reads and plans; changes nothing until the plan is approved."
        },
        {
            value: "auto",
            label: "Auto",
            about: "Claude Code's classifier approves or denies each tool call; you are asked only about what it leaves to you.",
            warn: true
        },
        {
            value: "dontAsk",
            label: "Don't ask",
            about: "Never asks: anything your rules do not already allow is denied."
        },
        {
            value: "bypassPermissions",
            label: "Bypass",
            about: "Runs every tool without asking. Asks you to confirm.",
            warn: true
        }
    ]
    // What Shift+Tab steps through, as in Claude Code: never into Auto,
    // Don't ask or Bypass.
    readonly property var cycle: ["default", "acceptEdits", "plan"]
    // The aliases Claude Code takes (its /model lists them), then "Other…"
    // in the menu for a full id.
    readonly property var models: ["default", "opus", "sonnet", "haiku", "fable", "best", "opusplan", "opus[1m]", "sonnet[1m]"]

    function modeOf(value) {
        const v = value || "default";
        return modes.find(m => m.value === v) ?? {
            value: v,
            label: v,
            about: ""
        };
    }

    function modeLabel(value) {
        return modeOf(value).label;
    }

    function warns(value) {
        return modeOf(value).warn === true;
    }

    // The mode after `value` for Shift+Tab; anything outside the cycle goes
    // back to default.
    function nextMode(value) {
        const i = cycle.indexOf(value || "default");
        return i < 0 ? "default" : cycle[(i + 1) % cycle.length];
    }

    // claude-opus-5-5 → Opus 5.5, claude-sonnet-4-5-20250929 → Sonnet 4.5,
    // opus[1m] → Opus (1M), opusplan → Opus plan; anything else as it is.
    function modelLabel(value) {
        if (!value || value === "default")
            return "Default model";
        let name = String(value);
        let suffix = "";
        const ctx = name.match(/\[(\d+)m\]$/i);
        if (ctx) {
            suffix = " (" + ctx[1] + "M)";
            name = name.slice(0, ctx.index);
        }
        const cap = s => s.charAt(0).toUpperCase() + s.slice(1);
        if (name === "opusplan")
            return "Opus plan" + suffix;
        const full = name.match(/^claude-([a-z]+)-(\d+)(?:-(\d))?(?:-\d{8})?$/);
        if (full)
            return cap(full[1]) + " " + full[2] + (full[3] !== undefined ? "." + full[3] : "") + suffix;
        if (/^[a-z]+$/.test(name))
            return cap(name) + suffix;
        return name + suffix;
    }

    spacing: Theme.spaceXs

    Chip {
        id: modelChip

        label: root.modelLabel(root.model)
        onClicked: root.modelClicked(modelChip)
    }

    Chip {
        id: modeChip

        label: root.modeLabel(root.mode)
        warn: root.warns(root.mode)
        onClicked: root.modeClicked(modeChip)
    }

    component Chip: Rectangle {
        id: chip

        property string label
        property bool warn: false

        signal clicked

        anchors.verticalCenter: parent ? parent.verticalCenter : undefined
        width: chipLabel.implicitWidth + 2 * Theme.spaceS
        height: chipLabel.implicitHeight + Theme.spaceXs
        radius: Theme.radiusChip
        color: chip.warn ? Qt.alpha(Theme.warn, 0.12) : chipArea.containsMouse ? Theme.surfaceHigh : "transparent"
        border.width: Theme.hairline
        border.color: chip.warn ? Theme.warn : Theme.surfaceHigh

        Text {
            id: chipLabel

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: chip.label
            color: chip.warn ? Theme.warn : chipArea.containsMouse ? Theme.foreground : Theme.text2
            font: Theme.hint
        }

        MouseArea {
            id: chipArea

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: chip.clicked()
        }
    }
}
