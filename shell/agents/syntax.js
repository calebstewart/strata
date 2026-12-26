.pragma library
// Code coloured by syntax, as rich text for a TextEdit or Text.
//
// strata-core tokenises code (crates/strata-core/src/agents/messages/
// highlight.rs) and sends `spans` beside the plain text: [[len, role], ...],
// runs that cover the text exactly, `len` in UTF-16 code units (what a JS
// string's slice() counts). Only lengths and role names come from there:
// every character of the text is escaped here, so a span can change a
// colour but never the text, and the agent's text is never read as markup.
//
// Pure functions of their arguments, so any view can use them (replies,
// tool inputs, the diff review) and nix/tests/syntax.nix can check them
// without Quickshell.

// The colour of each role, from the generated Theme: the one place roles
// meet colours. Plain text (`""`) takes the view's own colour. A diff's
// roles reuse the status colours, and line numbers are tertiary text.
function colours(theme) {
    return {
        "": null,
        keyword: theme.syntaxKeyword,
        type: theme.syntaxType,
        function: theme.syntaxFunction,
        string: theme.syntaxString,
        constant: theme.syntaxConstant,
        meta: theme.syntaxMeta,
        comment: theme.syntaxComment,
        added: theme.ok,
        removed: theme.error,
        hunk: theme.accent,
        gutter: theme.text3,
        // A session reference in a sent prompt (Conversation.qml).
        session: theme.accent
    };
}

// Every character that could be read as markup, and the line breaks (one
// character each in the document, so a selection in the drawn text is the
// same range of `text`).
function escape(s) {
    return s.replace(/[&<>"\n\u2028\u2029]/g, c => ({
                "&": "&amp;",
                "<": "&lt;",
                ">": "&gt;",
                "\"": "&quot;",
                "\n": "<br>",
                "\u2028": "&#x2028;",
                "\u2029": "&#x2029;"
            })[c]);
}

// `text` coloured by `spans`, as rich text in which every character of
// `text` is one character of the document; "" (draw it plain) when the
// spans are missing or malformed: a length that is not a non-negative
// integer, a role this file does not know, or lengths that do not add up to
// the text's length. Comments are also italic.
function markup(text, spans, theme) {
    const t = String(text ?? "");
    if (!Array.isArray(spans) || spans.length === 0)
        return "";
    const roles = colours(theme);
    let at = 0;
    let out = "";
    for (const span of spans) {
        if (!Array.isArray(span) || span.length !== 2)
            return "";
        const [len, role] = span;
        if (!Number.isInteger(len) || len < 0 || typeof role !== "string" || !Object.prototype.hasOwnProperty.call(roles, role))
            return "";
        if (at + len > t.length)
            return "";
        const run = escape(t.slice(at, at + len));
        at += len;
        if (len === 0)
            continue;
        const colour = roles[role];
        const coloured = colour === null ? run : "<font color=\"" + colour + "\">" + run + "</font>";
        out += role === "comment" ? "<i>" + coloured + "</i>" : coloured;
    }
    if (at !== t.length)
        return "";
    return "<span style=\"white-space:pre-wrap\">" + out + "</span>";
}
