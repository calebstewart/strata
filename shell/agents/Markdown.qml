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
// quotes. A link, or a web address written out as text, opens only on
// Ctrl+click (SelectableText.qml), and its scheme is checked again there;
// the address it opens is the text that is shown.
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
//
// A sent prompt is drawn the same way (Conversation.qml, BriefBubble.qml),
// with its session references: `findRefs` (Conversation.refRanges bound to
// the prompt's `sessionRefs`) finds them in each paragraph's or heading's
// text as drawn, outside inline code. Each is drawn in the accent (a font
// tag put between characters of strata-core's markup, never into a tag),
// and acts on Ctrl+click as in a plain prompt (SelectableText's `refs`):
// `refActivated`, and `hoveredRef` while the pointer is on one.
// `naturalWidth` is as wide as it needs to be: its widest paragraph, or all
// of `width` with a code block, table or rule, so a short prompt's bubble
// stays snug.
//
// A long code block (more than `foldLines` lines as drawn) folds to its
// first `keepLines`, with "Show N more lines" under them (N counts the
// code's own lines) and "Show less" once open. Folding only clips what is
// drawn: the text is whole, so selecting it (Ctrl+A) and its copy button
// give all of it. Whether a block is open is the caller's, by key
// ("code:<index>"), so it outlives the delegate (`isOpen`, `foldToggled`:
// Conversation.qml keeps it with its other open rows); without `isOpen`
// it is kept here. `openExtra` is the height the open blocks add, so a
// caller can tell a message long in itself from one with code opened.
import QtQuick
import ".."

Column {
    id: root

    property var blocks: []
    property string text: ""
    property color color: Theme.foreground
    // text => [{start, end, ...}]: the references in a block's text, or null.
    property var findRefs: null

    // Esc in a selection: the window gives the keyboard back to the reply box.
    signal escaped
    signal refActivated(var ref)

    // Long code blocks fold: past `foldLines` lines, to `keepLines`.
    readonly property int foldLines: 15
    readonly property int keepLines: 12
    // key => bool: whether that block is open, read in bindings; null to
    // keep it here. With it, a click is `foldToggled(key)`.
    property var isOpen: null
    signal foldToggled(string key)
    property var localOpen: ({})
    property int localRev: 0
    function opened(key) {
        return isOpen ? !!isOpen(key) : localRev >= 0 && !!localOpen[key];
    }
    function toggleFold(key) {
        if (isOpen) {
            foldToggled(key);
        } else {
            localOpen[key] = !localOpen[key];
            localRev++;
        }
    }

    // The height each open long block adds, by index (as `widths`).
    readonly property var extras: []
    property int extrasRev: 0
    function noteExtra(index, h) {
        if ((extras[index] ?? 0) !== h) {
            extras[index] = h;
            extrasRev++;
        }
    }
    readonly property real openExtra: {
        let h = 0;
        for (let i = 0; extrasRev >= 0 && i < shown.count; i++)
            h += extras[i] ?? 0;
        return h;
    }

    // The reference under the pointer, in any block; null for none.
    property var hoveredRef: null
    property var hoverOwner: null
    function noteHover(owner, ref) {
        if (ref !== null) {
            hoverOwner = owner;
            hoveredRef = ref;
        } else if (hoverOwner === owner) {
            hoverOwner = null;
            hoveredRef = null;
        }
    }

    // The width the blocks need, at most `width`: each block's, by index
    // (a code block, table or rule needs all of it: Infinity), noted as it
    // is laid out. Not notifying; `widthsRev` says they changed.
    readonly property var widths: []
    property int widthsRev: 0
    // The plain text's, without blocks.
    property real plainWidth: 0
    function noteWidth(index, w) {
        if (widths[index] !== w) {
            widths[index] = w;
            widthsRev++;
        }
    }
    readonly property real naturalWidth: {
        let w = shown.count === 0 ? plainWidth : 0;
        for (let i = 0; widthsRev >= 0 && i < shown.count; i++)
            w = Math.max(w, widths[i] ?? 0);
        return Math.min(w, width);
    }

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

    // `markup` as the text it draws: each character, entity and <br> one
    // character (as in the drawn document), and the ranges of that text in
    // inline code; `tags`: where each other tag sits, in those characters.
    function plainOf(markup) {
        let text = "";
        const code = [];
        const tags = [];
        let codeFrom = -1;
        for (let i = 0; i < markup.length; ) {
            const c = markup[i];
            if (c === "<") {
                const j = markup.indexOf(">", i);
                if (j < 0)
                    break;
                const tag = markup.slice(i, j + 1);
                i = j + 1;
                if (tag === "<br>") {
                    text += "\n";
                    continue;
                }
                if (tag === "<code>")
                    codeFrom = text.length;
                else if (tag === "</code>" && codeFrom >= 0) {
                    code.push([codeFrom, text.length]);
                    codeFrom = -1;
                }
                tags.push(text.length);
                continue;
            }
            if (c === "&") {
                const j = markup.indexOf(";", i);
                const entity = j > i ? markup.slice(i, j + 1) : "";
                const decoded = ({
                        "&amp;": "&",
                        "&lt;": "<",
                        "&gt;": ">",
                        "&quot;": "\""
                    })[entity];
                if (decoded !== undefined) {
                    text += decoded;
                    i = j + 1;
                    continue;
                }
            }
            text += c;
            i++;
        }
        return {
            text: text,
            code: code,
            tags: tags
        };
    }

    // A text block's references: those `findRefs` finds in its text, but
    // not in inline code.
    function blockRefs(markup) {
        if (!findRefs)
            return [];
        const p = plainOf(String(markup ?? ""));
        return findRefs(p.text).filter(r => !p.code.some(([a, b]) => r.start < b && r.end > a));
    }

    // `markup` with each of `refs` in the accent, where no tag falls inside
    // it: the font tags go between characters, never into a tag or entity.
    function withRefs(markup, refs) {
        const m = String(markup ?? "");
        if (refs.length === 0)
            return m;
        const tags = plainOf(m).tags;
        const ok = refs.filter(r => !tags.some(t => t > r.start && t < r.end));
        if (ok.length === 0)
            return m;
        const open = "<font color=\"" + Theme.accent + "\">";
        let out = "";
        let at = 0;
        const step = c => {
            for (const r of ok) {
                if (r.end === at)
                    out += "</font>";
            }
            for (const r of ok) {
                if (r.start === at)
                    out += open;
            }
            out += c;
            at++;
        };
        for (let i = 0; i < m.length; ) {
            const c = m[i];
            if (c === "<") {
                const j = m.indexOf(">", i);
                const tag = m.slice(i, j + 1);
                i = j + 1;
                if (tag === "<br>")
                    step(tag);
                else
                    out += tag;
                continue;
            }
            if (c === "&") {
                const j = m.indexOf(";", i);
                if (j > i && /^&(amp|lt|gt|quot);$/.test(m.slice(i, j + 1))) {
                    step(m.slice(i, j + 1));
                    i = j + 1;
                    continue;
                }
            }
            step(c);
            i++;
        }
        for (const r of ok) {
            if (r.end === at)
                out += "</font>";
        }
        return out;
    }

    // No blocks: the text, plain.
    SelectableText {
        id: plain

        visible: shown.count === 0 && root.text.length > 0
        width: root.width
        content: root.text
        color: root.color
        onEscaped: root.escaped()
        onImplicitWidthChanged: root.plainWidth = implicitWidth
        Component.onCompleted: root.plainWidth = implicitWidth
    }

    Repeater {
        id: blockRepeater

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

            // The width it needs: a paragraph's text (noted by it), or all.
            readonly property bool wide: blk.type !== "paragraph" && blk.type !== "heading"
            onWideChanged: {
                if (wide)
                    root.noteWidth(blk.index, Infinity);
            }
            Component.onCompleted: {
                if (wide)
                    root.noteWidth(blk.index, Infinity);
            }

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
                    id: para

                    readonly property int level: blk.type === "heading" ? blk.block.level ?? 1 : 0

                    width: body.width
                    // More space above a heading.
                    topPadding: level > 0 && blk.index > 0 ? Theme.spaceS : 0
                    // Rich text only for strata-core's markup (see the header
                    // and SelectableText.safe); never MarkdownText.
                    rich: true
                    refs: root.blockRefs(blk.block.markup)
                    content: root.styled(root.withRefs(blk.block.markup, refs))
                    onRefActivated: ref => root.refActivated(ref)
                    onHoveredRefChanged: root.noteHover(para, hoveredRef)
                    onImplicitWidthChanged: root.noteWidth(blk.index, blk.inset + implicitWidth)
                    Component.onCompleted: root.noteWidth(blk.index, blk.inset + implicitWidth)
                    color: root.color
                    font: level === 0 ? Theme.body : level <= 2 ? Theme.title : Theme.withFont(Theme.body, {
                        weight: Font.DemiBold
                    })
                    onEscaped: root.escaped()
                }
            }

            // Plain text in a box, coloured by syntax when it has spans, its
            // language in the corner.
            Component {
                id: codeBlock

                Rectangle {
                    id: box

                    readonly property string foldKey: "code:" + blk.index
                    readonly property string source: blk.block.text ?? ""
                    readonly property real lineHeight: code.lineCount > 0 ? code.implicitHeight / code.lineCount : 0
                    readonly property bool folds: code.lineCount > root.foldLines
                    readonly property bool open: root.opened(foldKey)
                    readonly property real keptHeight: root.keepLines * lineHeight
                    // The code's own lines past those shown, the last shown
                    // one counted shown even when it wraps on below.
                    readonly property int hidden: {
                        if (!folds || code.width <= 0)
                            return 0;
                        const at = code.positionAt(code.width, keptHeight - lineHeight / 2);
                        const text = source.replace(/\n$/, "");
                        const count = t => t.split("\n").length;
                        return Math.max(0, count(text) - count(text.slice(0, at)));
                    }
                    readonly property real extra: folds && open ? code.implicitHeight - keptHeight : 0
                    onExtraChanged: root.noteExtra(blk.index, extra)
                    Component.onCompleted: root.noteExtra(blk.index, extra)
                    Component.onDestruction: root.noteExtra(blk.index, 0)

                    width: body.width
                    height: clipper.height + 2 * Theme.spaceS + (folds ? fold.height + Theme.spaceXs : 0)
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
                            payload: box.source
                        }
                    }

                    // Folded, the code's first lines; the rest is there,
                    // clipped.
                    Item {
                        id: clipper

                        x: Theme.spaceM
                        y: Theme.spaceS
                        width: box.width - 2 * Theme.spaceM - corner.width - Theme.spaceS
                        height: box.folds && !box.open ? box.keptHeight : code.implicitHeight
                        clip: box.folds && !box.open

                        SelectableText {
                            id: code

                            width: parent.width
                            wrapMode: TextEdit.WrapAtWordBoundaryOrAnywhere
                            content: box.source
                            runs: blk.block.spans ?? null
                            color: Theme.text2
                            font: Theme.hint
                            onEscaped: root.escaped()
                        }
                    }

                    Text {
                        id: fold

                        objectName: "codeFold"
                        visible: box.folds
                        x: Theme.spaceM
                        y: clipper.y + clipper.height + Theme.spaceXs
                        textFormat: Text.PlainText
                        text: box.open ? "Show less" : box.hidden > 0 ? "Show " + box.hidden + (box.hidden === 1 ? " more line" : " more lines") : "Show more"
                        color: foldArea.containsMouse ? Theme.text2 : Theme.text3
                        font: Theme.label

                        MouseArea {
                            id: foldArea

                            anchors.fill: parent
                            anchors.margins: -Theme.spaceXs
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.toggleFold(box.foldKey)
                        }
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
