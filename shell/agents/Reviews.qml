pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Diff review's actions on a finished agent's branch (docs/agents.md, "Diff
// review"), for the inbox and the agent window alike: merge it into the
// branch the project's checkout is on, rebase it onto that branch, push it
// and open a pull request, dismiss the review, or discard the work. One at
// a time per agent.
//
//   Reviews.act("merge", agent, (err, message, result) => ...)
//
// `message` says what happened; `err.message` why nothing did (merge and
// rebase refuse a dirty checkout or a conflict, and never force).
//
// A pull request (#246) is two steps, so it is confirmed: `draft` writes
// its title and body (strata-core asks a model) and changes nothing; the
// surface shows them, and `act("pullRequest", ...)` then pushes and opens
// exactly that, `draft.draft` being its number.
//
//   Reviews.draft(agent, (err, draft) => ...)
//   Reviews.act("pullRequest", agent, done, { draft: draft.draft })
import Quickshell
import QtQuick
import ".."

Singleton {
    id: root

    // Agent id -> the action on its way.
    property var running: ({})

    readonly property var methods: ({
            merge: "agent.merge",
            rebase: "agent.rebase",
            pullRequest: "agent.pullRequest",
            dismiss: "agent.dismiss",
            discard: "agent.discard"
        })

    function busy(id) {
        return !!running[id];
    }

    // Starts `action` on `agent` (an `agents` part entry), with `params` of
    // its own, if any; false if one is on its way for it already.
    function act(action, agent, done, params) {
        const id = agent.id;
        if (running[id] || !methods[action])
            return false;
        running = Object.assign({}, running, { [id]: action });
        StrataState.call(methods[action], Object.assign({ id: id }, params ?? {}), (err, result) => {
            const left = Object.assign({}, running);
            delete left[id];
            running = left;
            if (done)
                done(err, err ? "" : describe(action, agent, result), result);
        });
        return true;
    }

    // Writes `agent`'s pull request (agent.pullRequest.draft): false if an
    // action is on its way for it already.
    function draft(agent, done) {
        const id = agent.id;
        if (running[id])
            return false;
        running = Object.assign({}, running, { [id]: "draft" });
        StrataState.call("agent.pullRequest.draft", { id: id }, (err, result) => {
            const left = Object.assign({}, running);
            delete left[id];
            running = left;
            if (done)
                done(err, result);
        });
        return true;
    }

    // What the second press would do, in one sentence.
    function confirmText(d) {
        if (!d)
            return "";
        const commits = d.commits === 1 ? "1 commit" : d.commits + " commits";
        if (d.existing)
            return "Push " + commits + " to " + d.branch + "'s pull request #" + d.existing.number + "?";
        return "Push " + d.branch + " to origin and open a pull request of " + commits + " into " + d.base + "?";
    }

    // What goes with it that the diff does not show, or "": commits of the
    // checkout's branch that origin does not have.
    function unseenText(d) {
        const n = d?.unseen?.commits ?? 0;
        if (n === 0)
            return "";
        const named = (d.unseen.subjects ?? []).map(s => "“" + s + "”");
        if (n > named.length)
            named.push((n - named.length) + " more");
        return "Includes " + (n === 1 ? "1 commit" : n + " commits") + " that Changes does not show, which origin's " + d.base + " does not have: " + named.join(", ");
    }

    function describe(action, agent, r) {
        const branch = agent.branch ?? agent.name;
        switch (action) {
        case "merge":
            if (r && r.upToDate)
                return r.into + " has everything on " + branch + " already.";
            return "Merged " + branch + " into " + (r ? r.into : "") + (r && r.fastForward ? " (fast-forward)." : ".");
        case "rebase":
            if (r && r.upToDate)
                return branch + " is on " + r.onto + " already.";
            return "Rebased " + branch + " onto " + (r ? r.onto : "") + ".";
        case "pullRequest":
            if (r && r.existing)
                return "Pushed " + (r.pushed === 1 ? "1 commit" : r.pushed + " commits") + " to #" + r.number + ": " + r.url;
            return "Opened " + (r ? r.url : "a pull request") + " from " + branch + " into " + (r ? r.base : "") + " (" + (r && r.pushed === 1 ? "1 commit" : (r ? r.pushed : 0) + " commits") + " pushed).";
        case "dismiss":
            return "Review closed. " + branch + " and its worktree stay.";
        case "discard":
            return "Discarded " + branch + " and its worktree.";
        }
        return "";
    }
}
