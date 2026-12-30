// Replies a session ended without taking, on their way back to the reply
// box: the logic of AgentWindow.qml's restoreUnsent. `prompts` are
// agent.prompt.unsent's: {uuid, text, truncated, attachments, lost}.
.pragma library

// What agent `agent` answered: the prompts to put back, and `closed`, the
// agents whose edit in `edits` (agent id → {uuid, text}, the queued replies
// being edited) is over. An intake conversation's come back with the
// project's next one, which is another agent. So a call that failed (-32001:
// the conversation ended meanwhile) closes none: the text is still needed.
function answered(err, result, agent, edits) {
    if (err || !result)
        return { prompts: [], closed: [] };
    const given = result.prompts ?? [];
    return {
        prompts: asTyped(given, edits),
        closed: Object.keys(edits).filter(id => id === agent || given.some(p => p.uuid === edits[id].uuid))
    };
}

// Puts `held` (answers not in a box yet: {tab, prompts}) before what the
// boxes (tab → text) have. Not while a send is on its way: its end clears
// the box, and the daemon has let go of them. Returns the texts that
// changed, by tab, and what is still held.
function place(held, sending, boxes) {
    if (sending)
        return { held: held, texts: {} };
    const changed = {};
    // The last first, as each goes before what is there.
    for (const h of held.slice().reverse()) {
        if (texts(h.prompts).length > 0)
            changed[h.tab] = joined(h.prompts, changed[h.tab] ?? boxes[h.tab] ?? "");
    }
    return { held: [], texts: changed };
}

// `prompts`, each being edited as it was typed (#388).
function asTyped(prompts, edits) {
    const typed = {};
    for (const id of Object.keys(edits))
        typed[edits[id].uuid] = edits[id].text;
    return prompts.map(p => typed[p.uuid] === undefined ? p : Object.assign({}, p, {
            text: typed[p.uuid],
            truncated: false
        }));
}

// The replies' texts, before what the box has already.
function joined(prompts, box) {
    return texts(prompts).concat(box.trim() !== "" ? [box] : []).join("\n\n");
}

function texts(prompts) {
    return prompts.map(p => p.text ?? "").filter(t => t.trim() !== "");
}

// Every attachment that comes back, and the names of those that do not.
// (Qt's JavaScript has no flatMap.)
function attachments(prompts) {
    return prompts.reduce((all, p) => all.concat(p.attachments ?? []), []);
}

function lost(prompts) {
    return prompts.reduce((all, p) => all.concat(p.lost ?? []), []);
}

// What the status line says of them; "" if nothing came back.
function status(prompts, intake) {
    const count = texts(prompts).length;
    const gone = lost(prompts);
    if (count === 0 && attachments(prompts).length === 0 && gone.length === 0)
        return "";
    return (intake ? "The orchestrator had not taken " : "The session ended before taking ")
        + (count === 0 ? "your reply: its attachments are back."
            : count === 1 ? "your reply: it is back in the box."
            : count + " replies: they are back in the box.")
        + (count > 0 && prompts.some(p => p.truncated === true) ? " Only the start of one was kept." : "")
        + (gone.length === 0 ? "" : " " + gone.join(", ") + (gone.length === 1 ? " is" : " are") + " no longer attached.");
}
