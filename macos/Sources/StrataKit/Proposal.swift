import Foundation
import Observation

/// A proposal's card, and what the user makes of it before starting it
/// (shell/agents/ProposalCard.qml).
@Observable
final class ProposalModel {
    /// Who proposed it: a project's intake, or a session. Or it was built from
    /// a GitHub issue.
    enum Source: Equatable {
        case intake(project: Int)
        case session
        case issue(IssueSource)
    }

    /// Empty for an issue's.
    let agent: String
    let source: Source
    /// What the fields were filled from.
    private(set) var proposal: Proposal
    /// One that came while the user was at work on this one. Nothing starts
    /// until they choose.
    private(set) var newer: Proposal?
    var title = ""
    var branch = ""
    var brief = ""
    /// `nil`: the project's default.
    var model: String?
    var isPlan = false
    private(set) var isStarting = false
    private(set) var isClosing = false
    /// Started or closed, which the daemon has yet to tell.
    private(set) var isSpent = false
    private(set) var error: String?
    /// One of its fields has the keyboard.
    @ObservationIgnored var hasKeyboard = false
    @ObservationIgnored var arrived = ContinuousClock.now
    /// How long after it came up it does not start: the key, or the click,
    /// was meant for what was there before.
    static let grace = Duration.milliseconds(500)

    init(_ proposal: Proposal, of agent: String, from source: Source) {
        self.agent = agent
        self.source = source
        self.proposal = proposal
        load(proposal)
    }

    private func load(_ proposal: Proposal) {
        self.proposal = proposal
        newer = nil
        title = proposal.title
        branch = proposal.branch
        brief = proposal.brief
        model = proposal.model
        isPlan = proposal.mode == "plan"
        error = nil
        isClosing = false
        isSpent = false
        arrived = .now
    }

    var issue: IssueSource? { if case .issue(let issue) = source { issue } else { nil } }

    var isEdited: Bool {
        title != proposal.title || branch != proposal.branch || brief != proposal.brief
            || model != proposal.model || isPlan != (proposal.mode == "plan")
    }

    /// The card as edited.
    var edited: Proposal {
        func trim(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
        return Proposal(
            title: trim(title), branch: trim(branch), brief: trim(brief), model: model,
            mode: isPlan ? "plan" : nil, proposedAt: proposal.proposedAt)
    }

    var isIdle: Bool { !isStarting && !isClosing && !isSpent }

    var isReady: Bool {
        let card = edited
        return isIdle && newer == nil && !card.title.isEmpty && !card.branch.isEmpty && !card.brief.isEmpty
    }

    /// Picks the model for the card it was offered on, which another may have
    /// replaced since. `nil`: the project's default.
    func choose(model: String?, for proposedAt: Double) {
        if isIdle, proposal.proposedAt == proposedAt { self.model = model }
    }

    /// The daemon's card, which comes again with every change of its agent.
    func update(_ proposal: Proposal) {
        guard proposal != self.proposal else {
            newer = nil
            return
        }
        guard proposal != newer else { return }
        if isStarting || isEdited && !isClosing && !isSpent {
            newer = proposal
        } else {
            load(proposal)
        }
    }

    /// Shows the newer one in place of what was edited.
    func takeNewer() {
        if isIdle, let newer { load(newer) }
    }

    /// Goes on with what was edited.
    func keepEdits() {
        guard isIdle, let newer else { return }
        proposal = newer
        self.newer = nil
    }

    /// The card to start, unless it may not be now.
    func begin() -> Proposal? {
        guard isReady, .now - arrived >= Self.grace else { return nil }
        isStarting = true
        error = nil
        return edited
    }

    func started() {
        isStarting = false
        if let newer { load(newer) } else { isSpent = true }
    }

    func failed(_ why: String) {
        isStarting = false
        error = why
    }

    /// The proposal to close, unless it may not be now.
    func beginClosing() -> Proposal? {
        guard isIdle else { return nil }
        isClosing = true
        return proposal
    }

    /// `false` if it could not be. Another may have come meanwhile, which
    /// stays.
    func closed(_ proposal: Proposal, _ isClosed: Bool) {
        guard proposal == self.proposal else { return }
        isClosing = false
        isSpent = isClosed
    }
}

// MARK: The window's part

extension AgentModel {
    /// The proposal shown above the reply box.
    var card: ProposalModel? { card(on: selected) }

    func card(on tab: Tab) -> ProposalModel? {
        let isIntake = tab == .intake
        if isIntake, let ask = cards.ask, !ask.isAnswered { return nil }
        let agent = agent(on: tab)
        let id = isIntake ? intake.part?.agent : agent?.isHosted == true ? agent?.id : nil
        return id.flatMap { proposals[$0] }.flatMap { $0.isSpent ? nil : $0 } ?? (isIntake ? issues.card : nil)
    }

    func updateProposals(of agents: [Agent]) {
        for agent in agents {
            if let id = agent.id { propose(agent.proposal, of: id, from: .session) }
        }
    }

    func updateIntakeProposal() {
        guard let part = intake.part else { return }
        for (agent, card) in proposals where card.source != .session && agent != part.agent {
            propose(nil, of: agent, from: card.source)
        }
        propose(part.proposal, of: part.agent, from: .intake(project: project))
        issues.update(conversation: intake.isStarted ? part.agent : nil, filed: part.githubReceipt?.filed)
    }

    private func propose(_ proposal: Proposal?, of agent: String, from source: ProposalModel.Source) {
        if let proposal, let card = proposals[agent] {
            card.update(proposal)
        } else if let proposal {
            proposals[agent] = ProposalModel(proposal, of: agent, from: source)
        } else {
            removeProposal(of: agent)
        }
    }

    func removeProposal(of agent: String) {
        guard let card = proposals.removeValue(forKey: agent), card.hasKeyboard else { return }
        card.hasKeyboard = false
        // The keyboard would go with it.
        if selected == tab(of: agent) { onFocus() }
    }

    private func tab(of card: ProposalModel) -> Tab { card.issue == nil ? tab(of: card.agent) : .intake }

    func start(_ card: ProposalModel, inBackground: Bool) async {
        let issue = card.issue?.number
        if let issue, issues.starting.contains(issue) { return }
        guard let edited = card.begin() else { return }
        let tab = tab(of: card)
        if let issue { issues.begin(issue) }
        defer { if let issue { issues.end(issue) } }
        let shown = self.card
        starts += 1
        let number = starts
        let wasConnected = isConnected
        say(nil, on: tab)
        do {
            // Its conversation ends with it.
            let ends =
                switch card.source {
                case .intake: true
                case .session: false
                case .issue(let issue): current(issue.origin) != nil
                }
            if ends, try await !takeBackQueued() {
                throw CallError(message: "This conversation has ended: nothing was started.")
            }
            let id =
                switch card.source {
                case .intake(let project): try await backend.start(proposalOf: project, edited)
                case .session: try await backend.start(proposalOf: card.agent, edited)
                case .issue(let issue):
                    try await backend.start(
                        issue: issue.number, of: issue.project, edited, from: current(issue.origin))
                }
            // What the user has gone on to keeps the keyboard.
            let now = self.card
            let hasMovedOn =
                now !== card && (now?.hasKeyboard == true || issue != nil && now != nil && now !== shown)
            card.started()
            if let issue {
                issues.started(issue, as: id, titled: edited.title)
                foldBrief(of: id)
            }
            noteShownCard()
            // Not when the user has gone elsewhere, or started another.
            if inBackground || number != starts || selected != tab || hasMovedOn {
                note("Started “\(edited.title)” in the background.", on: tab)
            } else {
                show(id)
            }
        } catch {
            var why = StrataKit.text(of: error)
            if wasConnected, error as? CallError == .disconnected {
                why = "The connection to strata was lost. The session may have started: look before trying again."
            }
            card.failed(why)
            // Nothing shows the card's own.
            if self.card(on: tab) !== card { say(why, on: tab) }
        }
    }

    /// Closes it without starting it. The one who proposed it is told with
    /// the next prompt.
    func close(_ card: ProposalModel) {
        // The newer one is not what they closed: it is shown.
        if card.newer != nil { return card.takeNewer() }
        guard let proposal = card.beginClosing() else { return }
        if let issue = card.issue {
            issues.drop(issue.number)
            noteShownCard()
            return onFocus()
        }
        attempt(on: tab(of: card)) { [self] backend in
            do {
                switch card.source {
                case .intake(let project):
                    try await backend.dismiss(proposalOf: project, at: proposal.proposedAt)
                case .session:
                    try await backend.dismiss(proposalOf: card.agent, at: proposal.proposedAt)
                case .issue: break
                }
                card.closed(proposal, true)
                noteShownCard()
            } catch {
                let isThere = card.proposal == proposal
                card.closed(proposal, false)
                if isThere { throw error }
            }
        }
        onFocus()
    }

    /// Esc: the turn if one runs, else the card. A prompt on its way is
    /// about the card, which then stays. So does one with a newer one to
    /// choose: the key would throw away what was edited.
    func escape() {
        guard let card, !isBusy else { return interrupt() }
        if !sending.contains(selected), card.newer == nil { close(card) }
    }

    /// Esc in one of the card's fields: what was edited stays.
    func escape(from card: ProposalModel) {
        if card.isEdited, !isBusy { onFocus() } else { escape() }
    }

    /// Cmd+Enter, or with Shift: the plan that waits, else the proposal. It
    /// never approves a GitHub change or a message, but sends what was typed.
    func approve(inBackground: Bool) {
        if let plan {
            if !inBackground { Task { await answer(plan, approve: true) } }
        } else if let card {
            Task { await start(card, inBackground: inBackground) }
        } else if ask != nil, !inBackground {
            Task { await send() }
        }
    }
}
