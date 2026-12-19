pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Diff review's actions on a finished agent's branch (docs/agents.md, "Diff
// review"), for the inbox and the agent window alike: merge it into the
// branch the project's checkout is on, rebase it onto that branch, dismiss
// the review, or discard the work. One at a time per agent.
//
//   Reviews.act("merge", agent, (err, message) => ...)
//
// `message` says what happened; `err.message` why nothing did (merge and
// rebase refuse a dirty checkout or a conflict, and never force).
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
            dismiss: "agent.dismiss",
            discard: "agent.discard"
        })

    function busy(id) {
        return !!running[id];
    }

    // Starts `action` on `agent` (an `agents` part entry); false if one is
    // on its way for it already.
    function act(action, agent, done) {
        const id = agent.id;
        if (running[id] || !methods[action])
            return false;
        running = Object.assign({}, running, { [id]: action });
        StrataState.call(methods[action], { id: id }, (err, result) => {
            const left = Object.assign({}, running);
            delete left[id];
            running = left;
            if (done)
                done(err, err ? "" : describe(action, agent, result));
        });
        return true;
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
        case "dismiss":
            return "Review closed. " + branch + " and its worktree stay.";
        case "discard":
            return "Discarded " + branch + " and its worktree.";
        }
        return "";
    }
}
