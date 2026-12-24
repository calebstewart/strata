// When the agent window offers its approve bar (#386, ApproveBar.qml): the
// session's design is ready to be judged. strata-core refuses an approval
// in any other case too (agent.design.approve); this only decides what the
// window shows.
.pragma library

// The page an ExitPlanMode plan is shown as (crates/strata-core/src/agents/plan.rs).
var PLAN_PATH = ".strata/design/plan.html";

// `s`: {agent (the `agents` part's entry, or null), handedOff, newTab,
// intake (the intake tab is shown), design (the `designs` part's entry,
// or null), notes (its unsent ones), reviewNotes, pending (how many
// requests wait on the user)}.
function shows(s) {
    const a = s.agent;
    if (!a || !a.hosted || s.handedOff || s.newTab || s.intake)
        return false;
    // Its turn is over: not working, not blocked on anything.
    if (a.state !== "idle" && a.state !== "done")
        return false;
    if ((s.pending ?? 0) > 0)
        return false;
    const d = s.design;
    // A plan's page (#378) is approved on its request card, and stays shown
    // once it is: never here.
    if (!d || d.approved === true || d.path === PLAN_PATH)
        return false;
    return (s.notes ?? []).length === 0 && (s.reviewNotes ?? []).length === 0;
}

// Which design and revision a bar is for: the chips start again from the
// settings whenever this changes.
function key(agentId, design) {
    return design ? agentId + "\u0000" + design.design + "\u0000" + design.rev : "";
}

// The message Approve sends with these chips (agent.design.approval's
// `messages`), or "" before it is known.
function message(approval, pullRequest, codeReview) {
    const all = approval ? approval.messages ?? [] : [];
    return all[(pullRequest ? 2 : 0) + (codeReview ? 1 : 0)] ?? "";
}
