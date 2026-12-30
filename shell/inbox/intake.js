// What projects' intake conversations wait on the user for, as rows of the
// inbox (#642): Inbox.qml puts them in its groups, InboxRow.qml draws them.
.pragma library

// What a GitHub write would do, on one line. The card has all of it.
function writeText(w) {
    const number = item => "#" + (item?.number ?? "?");
    switch (w.kind) {
    case "create":
        return "New issue in " + w.repo + ": " + (w.title ?? "");
    case "update":
        return "Edit " + number(w.issue) + " in " + w.repo + ": " + (w.issue?.title ?? "");
    case "close_duplicate":
        return "Close " + number(w.target) + " in " + w.repo + " as a duplicate of " + number(w.original);
    default:
        return "A change in " + w.repo;
    }
}

// The rows, oldest first, from the `intake` and `agents` parts: `messages`
// (the turn waits until they are sent or declined, so they need you) and
// `writes` (GitHub changes, which hold nothing up). Neither shows the text
// that would go, nor sends or approves it: that is done on the card. A key
// has the time too, as the daemon counts ids from 1 again after a restart.
function rows(intakes, agents) {
    const messages = [];
    const writes = [];
    for (const i of intakes ?? []) {
        const agent = (agents ?? []).find(a => a.id === i.agent) ?? null;
        const row = (group, card, text, note) => ({
                    kind: "intake",
                    key: "i:" + i.agent + ":" + group + ":" + card.id + ":" + card.proposedAt,
                    group: group,
                    agent: null,
                    intake: {
                        agent: i.agent,
                        name: agent?.title || "Project intake",
                        project: i.project,
                        projectName: agent?.projectName ?? null,
                        text: text,
                        note: note,
                        since: card.proposedAt
                    }
                });
        if (i.message)
            messages.push(row("need", i.message, "Message to " + (i.message.to?.title ?? "a session"), "↵ shows it in the project's tab, where you can send or decline it."));
        if (i.githubWrite)
            writes.push(row("github", i.githubWrite, writeText(i.githubWrite), "↵ shows it in the project's tab, where you can approve or decline it."));
    }
    const oldest = (x, y) => x.intake.since - y.intake.since;
    return { messages: messages.sort(oldest), writes: writes.sort(oldest) };
}

// Requests' and messages' rows as one queue, oldest first.
function queue(requests, messages) {
    const at = row => row.intake ? row.intake.since : row.request.askedAt ?? 0;
    return requests.concat(messages).sort((x, y) => at(x) - at(y));
}
