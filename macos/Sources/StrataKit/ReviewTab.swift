import Foundation

/// Changes, closed sessions and Delete… in an agent window.
extension AgentModel {
    /// The changes shown instead of the conversation.
    var review: ReviewModel? {
        guard let id = agent?.id, id == reviewing, agent?.worktree != nil else { return nil }
        return reviewModels[id]
    }

    func showChanges(_ on: Bool) {
        reviewing = on ? agent?.id : nil
        followReview()
        onFocus()
    }

    /// Shows a session's changes, once the daemon lists it.
    func showChanges(of id: String) {
        show(id)
        reviewing = id
        followReview()
        onFocus()
    }

    /// Reads the changes that are shown again when their agent did
    /// something, and no others.
    func followReview() {
        let all = sessions
        for id in reviewModels.keys where !all.contains(where: { $0.id == id }) {
            reviewModels[id]?.notes.end()
            reviewModels[id] = nil
        }
        if let agent, let id = agent.id, id == reviewing, agent.worktree != nil, reviewModels[id] == nil {
            let review = ReviewModel(agent, id: id, backend: backend, reviews: reviews, theme: theme)
            review.onLeave = { [weak self] in self?.showChanges(false) }
            review.onBrowse = { [weak self] in self?.onBrowse($0) }
            review.onLateError = { [weak self] in self?.say($0, on: .agent(id)) }
            review.notes.onSend = { [weak self] in self?.sendNotes(of: id) }
            review.notes.canSend = { [weak self] in self?.canSendNotes(of: id) ?? false }
            review.notes.designNotes = { [weak self] in self?.designs.all[id]?.notes.count ?? 0 }
            review.notes.goNext = { [weak self] in self?.asked == nil }
            reviewModels[id] = review
        }
        let shown = review
        for (id, review) in reviewModels {
            if let agent = all.first(where: { $0.id == id }) { review.update(agent) }
            if review !== shown { review.hide() }
        }
        shown?.show()
        noteShownCard()
        deletion?.update(all)
    }

    // MARK: Closed sessions

    func followClosed() {
        closed.onError = { [weak self] in self?.say($0, on: .new) }
        closed.onReopened = { [weak self] reopened in
            guard let self else { return }
            if reopened.transcriptOnly == true {
                note(
                    "Its worktree and branch are gone: only the conversation is back.",
                    on: .agent(reopened.agent))
            }
            // Not when the user has gone to another tab meanwhile.
            if selected == .new { show(reopened.agent) }
        }
        closed.onDiscard = { [weak self] in self?.delete(.closed($0)) }
    }

    /// The keys of an empty box go to the list of closed sessions.
    func pressClosed(_ key: ReplyKey, isRepeat: Bool) -> Bool {
        selected == .new && draft.isEmpty && chips.isEmpty && staging[.new] == nil
            && closed.press(key, isRepeat: isRepeat)
    }

    // MARK: Delete…

    func delete(_ subject: Deletion.Subject) {
        guard deletion == nil,
            let deletion = Deletion(subject, in: project, backend: backend)
        else { return }
        deletion.lostNotes = { [reviews] in reviews.notes.unsent(of: deletion.agent).loss }
        self.deletion = deletion
        let tab: Tab = if case .session = subject { .agent(deletion.agent) } else { .new }
        say(nil, on: tab)
        let onError: @MainActor (String) -> Void = { [weak self] in self?.say($0, on: tab) }
        Task {
            await onDelete(deletion, onError)
            self.deletion = nil
            if case .closed = subject { closed.load() }
            onFocus()
        }
    }
}
