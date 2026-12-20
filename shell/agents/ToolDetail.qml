// A tool call, expanded (Conversation.qml): its input, then its output.
//
// The input's fields that are code (strata-core's `code`: a Bash command,
// an edit's strings, a file written) are drawn as labelled blocks, coloured
// by syntax when they have spans; the rest of the input stays a small JSON
// dump. A Read's output is coloured with its spans, line numbers as a
// gutter. Each piece is plain text, selectable on its own (SelectableText):
// spans change colours, never the text. `inputText` is the whole input as
// JSON, for the call's copy button. A message sent to another session
// (`SendMessage`) shows as markdown (`messageBlocks`, strata-core's).
import QtQuick
import ".."

Column {
    id: root

    // The input: the stream's (strings cut short) or the whole call's.
    property var input: null
    // [{field, lang, spans}], the input's fields that are code.
    property var code: []
    property bool hasOutput: false
    property string output: ""
    property var outputSpans: null
    property bool isError: false
    // A SendMessage's `message` as strata-core's markdown blocks, or null.
    property var messageBlocks: null
    signal escaped

    readonly property bool hasMessage: Array.isArray(messageBlocks) && messageBlocks.length > 0

    // The whole input, as the tool got it (or as cut for the stream).
    readonly property string inputText: pretty(input)
    // The code fields that are strings in `input`, with their text.
    readonly property var blocks: {
        const out = [];
        for (const c of Array.isArray(code) ? code : []) {
            const text = c && typeof c.field === "string" ? fieldText(input, c.field) : null;
            if (text !== null)
                out.push({ field: c.field, lang: c.lang ?? "", text: text, spans: c.spans ?? null });
        }
        return out;
    }
    // The input without those fields; "" when nothing is left.
    readonly property string rest: {
        const left = without(input, blocks.map(b => b.field).concat(hasMessage ? ["message"] : []));
        return left === undefined ? "" : pretty(left);
    }

    spacing: Theme.spaceS

    function pretty(value) {
        if (value === undefined || value === null)
            return "";
        if (typeof value === "string")
            return value;
        try {
            return JSON.stringify(value, null, 2);
        } catch (e) {
            return String(value);
        }
    }

    // The string at `field` (keys and array indexes joined by "."), or null.
    function fieldText(value, field) {
        let at = value;
        for (const key of field.split(".")) {
            if (at === null || typeof at !== "object" || !Object.prototype.hasOwnProperty.call(at, key))
                return null;
            at = at[key];
        }
        return typeof at === "string" ? at : null;
    }

    // `value` without the `fields`; objects and arrays left with nothing in
    // them go too. `undefined` when nothing is left.
    function without(value, fields, prefix) {
        const path = prefix ?? "";
        if (path !== "" && fields.indexOf(path) >= 0)
            return undefined;
        if (value === null || typeof value !== "object")
            return value;
        const key = k => path === "" ? String(k) : path + "." + k;
        if (Array.isArray(value)) {
            const items = value.map((v, i) => without(v, fields, key(i)));
            return items.every(v => v === undefined) && value.length > 0 ? undefined : items.map(v => v === undefined ? {} : v);
        }
        const out = {};
        let kept = 0;
        for (const k of Object.keys(value)) {
            const v = without(value[k], fields, key(k));
            if (v !== undefined) {
                out[k] = v;
                kept++;
            }
        }
        return kept === 0 && Object.keys(value).length > 0 ? undefined : out;
    }

    Column {
        visible: root.hasMessage
        width: root.width
        spacing: Theme.spaceXs

        Text {
            textFormat: Text.PlainText
            text: "message"
            color: Theme.text3
            font: Theme.hint
        }

        Rectangle {
            width: parent.width
            height: messageText.implicitHeight + 2 * Theme.spaceS
            radius: Theme.radiusRow
            color: Theme.background

            Markdown {
                id: messageText

                x: Theme.spaceM
                y: Theme.spaceS
                width: parent.width - 2 * Theme.spaceM
                blocks: root.hasMessage ? root.messageBlocks : []
                text: root.hasMessage ? root.fieldText(root.input, "message") ?? "" : ""
                onEscaped: root.escaped()
            }
        }
    }

    // By index: as a model's `modelData`, the spans' nested arrays would
    // not stay JS arrays.
    Repeater {
        model: root.blocks.length

        Column {
            required property int index
            readonly property var modelData: root.blocks[index] ?? ({})

            width: root.width
            spacing: Theme.spaceXs

            Text {
                width: parent.width
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: modelData.field + (modelData.lang !== "" ? " · " + modelData.lang : "")
                color: Theme.text3
                font: Theme.hint
            }

            Rectangle {
                width: parent.width
                height: block.implicitHeight + 2 * Theme.spaceXs
                radius: Theme.radiusRow
                color: Theme.background

                SelectableText {
                    id: block

                    x: Theme.spaceS
                    y: Theme.spaceXs
                    width: parent.width - 2 * Theme.spaceS
                    wrapMode: TextEdit.WrapAnywhere
                    content: modelData.text
                    runs: modelData.spans
                    color: Theme.text2
                    font: Theme.hint
                    onEscaped: root.escaped()
                }
            }
        }
    }

    SelectableText {
        id: restText

        visible: root.rest !== ""
        width: root.width
        wrapMode: TextEdit.WrapAnywhere
        content: root.rest
        color: Theme.text2
        font: Theme.hint
        onEscaped: root.escaped()
    }

    SelectableText {
        id: outputText

        visible: root.hasOutput
        width: root.width
        wrapMode: TextEdit.WrapAnywhere
        content: root.output
        runs: root.isError ? null : root.outputSpans
        color: root.isError ? Theme.error : Theme.foreground
        font: Theme.hint
        onEscaped: root.escaped()
    }
}
