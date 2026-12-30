// What the cards for a GitHub write and a message say of their text
// (GithubWriteCard.qml, MessageCard.qml), so that what goes out is what the
// user saw. strata-core has the one rule for characters that cannot be seen
// (docs/protocol.md): it takes them out of what the orchestrator proposed,
// and refuses them in what the user edited, with the text to show instead.
.pragma library

function count(n) {
    return n === 1 ? "1 character that cannot be seen was" : n + " characters that cannot be seen were";
}

// Under a card whose `hidden` characters strata-core took out; "" for none.
function tookOut(hidden) {
    return hidden > 0 ? count(hidden) + " taken out." : "";
}

// Under a field of `lines` lines, `height` high, with `room` for them; ""
// when all show. Half a line over is only rounding.
function more(lines, height, room) {
    if (height - room < height / lines / 2)
        return "";
    return lines + " lines: scroll to read all of it";
}

// What a card does about `err`, the answer to its call: `error` to show, and
// the fields (`now`: name → text, those it sent) whose text is replaced.
// A field that changed since it was sent keeps what it has.
function refused(err, sent, now) {
    const data = err.data;
    if (!data || data.reason !== "hidden_chars")
        return { error: err.message, fields: {} };
    const fields = {};
    for (const name of Object.keys(now)) {
        if (typeof data[name] === "string" && now[name].trim() === sent[name])
            fields[name] = data[name];
    }
    return {
        error: count(data.hidden) + " taken out of your text. Nothing has gone yet: look at it, and try again.",
        fields: fields
    };
}
