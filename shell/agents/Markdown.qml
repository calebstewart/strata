// An agent's reply as markdown, drawn from the blocks strata-core makes of
// it (a `reply` item's `blocks`: docs/protocol.md, "Agent messages", and
// crates/strata-core/src/agents/messages/markdown.rs). The shell never
// parses the agent's text itself, and never hands it to Text.MarkdownText or
// Text.RichText: those read HTML and can load images.
//
// A block is a paragraph or heading (`markup`, strata-core's fixed subset of
// StyledText: escaped text with b, i, s, code, br and http/https/mailto
// links, written by strata-core and never copied from the reply), a code
// block (plain `text`, with its `lang`), a table (cells are markup) or a
// rule. A code block's `spans`, when strata-core sends them, colour its
// text by syntax (syntax.js); without them it is one colour, as from an
// older strata-core. `indent`, `marker` and `quote` place it in lists and
// quotes. A link
// opens only when clicked, through Qt.openUrlExternally, and its scheme is
// checked again here; the address it opens is the text that is shown.
//
// Text is selectable with the mouse, within one paragraph, heading, table cell
// or code block (SelectableText.qml; Esc gives the keyboard back through
// `escaped`), and each code block has a copy button for just its code.
// Selecting never writes the clipboard.
//
// `blocks` can be replaced as a reply grows: blocks that stay are updated
// in place (only the last one usually changes), so nothing is rebuilt and
// the height only grows at the end. Without blocks (an older strata-core)
// the reply's `text` is shown as plain text.
import QtQuick
import ".."

Column {
    id: root

    property var blocks: []
    property string text: ""
    property color color: Theme.foreground

    // Esc in a selection: the window gives the keyboard back to the reply box.
    signal escaped

    // The blocks shown, by type only: each delegate reads its block from
    // `blocks` by index, so a block that changes is updated in place.
    ListModel {
        id: shown
    }

    function sync() {
        const all = Array.isArray(blocks) ? blocks : [];
        while (shown.count > all.length)
            shown.remove(shown.count - 1);
        for (let i = 0; i < all.length; i++) {
            const type = String(all[i]?.type ?? "");
            if (i >= shown.count)
                shown.append({ type: type });
            else if (shown.get(i).type !== type)
                shown.setProperty(i, "type", type);
        }
    }

    onBlocksChanged: sync()
    Component.onCompleted: sync()

    // Inline code: StyledText has no monospace or background, so a colour.
    // `<code>` is only ever strata-core's own tag (every `<` in the text is
    // escaped), so this swaps tags, never text.
    function styled(markup) {
        return String(markup ?? "").replace(/<code>/g, "<font color=\"" + Theme.notify + "\">").replace(/<\/code>/g, "</font>");
    }

    function openLink(link) {
        // strata-core only lets these through; check again all the same.
        if (/^(https?:\/\/|mailto:)/i.test(link))
            Qt.openUrlExternally(link);
    }

    // No blocks: the text, plain.
    SelectableText {
        visible: shown.count === 0 && root.text.length > 0
        width: root.width
        content: root.text
        color: root.color
        onEscaped: root.escaped()
    }

    Repeater {
        model: shown

        delegate: Item {
            id: blk

            required property int index
            required property string type

            readonly property var block: (root.blocks ?? [])[index] ?? ({})
            readonly property int quote: Math.max(0, block.quote ?? 0)
            readonly property int indent: Math.max(0, block.indent ?? 0)
            // Quotes, then lists, each a step in.
            readonly property real inset: quote * Theme.spaceM + indent * Theme.spaceXl
            readonly property var previous: blk.index > 0 ? (root.blocks ?? [])[blk.index - 1] ?? ({}) : null
            // The space above: a list's items sit closer than paragraphs.
            readonly property real gap: !previous ? 0 : indent > 0 && (previous.indent ?? 0) > 0 ? Theme.spaceXs : Theme.spaceS

            width: root.width
            height: body.y + body.height

            // One bar per quote level, reaching up across the gap when the
            // block above is in that quote too, so a quote's bars run on.
            Repeater {
                model: blk.quote

                Rectangle {
                    required property int index

                    x: index * Theme.spaceM
                    y: blk.previous && (blk.previous.quote ?? 0) > index ? 0 : blk.gap
                    width: Theme.hairline * 2
                    height: blk.height - y
                    color: Theme.muted
                }
            }

            // A list item's marker, right-aligned in the step before it.
            Text {
                visible: (blk.block.marker ?? "") !== ""
                x: blk.inset - Theme.spaceXl
                y: body.y
                width: Theme.spaceXl - Theme.spaceS
                horizontalAlignment: Text.AlignRight
                textFormat: Text.PlainText
                text: blk.block.marker ?? ""
                color: Theme.text2
                font: Theme.body
                lineHeight: 1.15
            }

            Loader {
                id: body

                x: blk.inset
                y: blk.gap
                width: Math.max(0, blk.width - blk.inset)
                sourceComponent: ({
                        paragraph: textBlock,
                        heading: textBlock,
                        code: codeBlock,
                        table: tableBlock,
                        rule: ruleBlock
                    })[blk.type] ?? null
            }

            Component {
                id: textBlock

                SelectableText {
                    readonly property int level: blk.type === "heading" ? blk.block.level ?? 1 : 0

                    width: body.width
                    // More space above a heading.
                    topPadding: level > 0 && blk.index > 0 ? Theme.spaceS : 0
                    // Rich text only for strata-core's markup (see the header
                    // and SelectableText.safe); never MarkdownText.
                    rich: true
                    content: root.styled(blk.block.markup)
                    color: root.color
                    font: level === 0 ? Theme.body : level <= 2 ? Theme.title : Theme.withFont(Theme.body, {
                        weight: Font.DemiBold
                    })
                    onLinkActivated: link => root.openLink(link)
                    onEscaped: root.escaped()
                }
            }

            // Plain text in a box, coloured by syntax when it has spans, its
            // language in the corner.
            Component {
                id: codeBlock

                Rectangle {
                    width: body.width
                    height: code.implicitHeight + 2 * Theme.spaceS
                    radius: Theme.radiusRow
                    color: Theme.surface
                    border.width: Theme.hairline
                    border.color: Theme.surfaceHigh

                    HoverHandler {
                        id: hover
                    }

                    // The language, then (on hover) the copy button, in the
                    // corner.
                    Row {
                        id: corner

                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.rightMargin: Theme.spaceS
                        anchors.topMargin: Theme.spaceXs
                        spacing: Theme.spaceS

                        Text {
                            id: lang

                            anchors.verticalCenter: parent.verticalCenter
                            visible: text.length > 0
                            textFormat: Text.PlainText
                            text: blk.block.lang ?? ""
                            color: Theme.text3
                            font: Theme.hint
                        }

                        CopyButton {
                            compact: true
                            // Kept while it says Copied, even off the box.
                            opacity: hover.hovered || done ? 1 : 0
                            enabled: opacity > 0
                            payload: blk.block.text ?? ""
                        }
                    }

                    SelectableText {
                        id: code

                        x: Theme.spaceM
                        y: Theme.spaceS
                        width: parent.width - 2 * Theme.spaceM - corner.width - Theme.spaceS
                        wrapMode: TextEdit.WrapAtWordBoundaryOrAnywhere
                        content: blk.block.text ?? ""
                        runs: blk.block.spans ?? null
                        color: Theme.text2
                        font: Theme.hint
                        onEscaped: root.escaped()
                    }
                }
            }

            // A table: the header in bold, columns as wide as their widest
            // cell, at most an equal share of the width. Columns are not
            // aligned as the table asks (`align`): all start on the left.
            Component {
                id: tableBlock

                Item {
                    id: table

                    readonly property var header: blk.block.header ?? []
                    readonly property var rows: blk.block.rows ?? []
                    readonly property int columns: Math.max(1, header.length)
                    readonly property real cellMax: (width - (columns - 1) * grid.columnSpacing) / columns
                    // Header then rows, each padded or cut to the columns.
                    readonly property var cells: {
                        const out = [];
                        for (const [r, row] of [header].concat(rows).entries())
                            for (let c = 0; c < columns; c++)
                                out.push({ markup: (row ?? [])[c] ?? "", head: r === 0 });
                        return out;
                    }

                    width: body.width
                    height: grid.height
                    clip: true

                    Grid {
                        id: grid

                        columns: table.columns
                        columnSpacing: Theme.spaceL
                        rowSpacing: Theme.spaceXs

                        Repeater {
                            model: table.cells

                            SelectableText {
                                required property var modelData

                                width: Math.min(implicitWidth, table.cellMax)
                                rich: true
                                content: root.styled(modelData.markup)
                                color: modelData.head ? root.color : Theme.text2
                                font: modelData.head ? Theme.withFont(Theme.body, {
                                    weight: Font.DemiBold
                                }) : Theme.body
                                onLinkActivated: link => root.openLink(link)
                                onEscaped: root.escaped()
                            }
                        }
                    }
                }
            }

            Component {
                id: ruleBlock

                Item {
                    width: body.width
                    height: Theme.spaceS * 2

                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width
                        height: Theme.hairline
                        color: Theme.muted
                    }
                }
            }
        }
    }
}
