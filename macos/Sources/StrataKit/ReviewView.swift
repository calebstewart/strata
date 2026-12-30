import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)
private let label = Font.system(size: 13, weight: .medium)

/// Conversation or Changes, in the window's header.
struct ReviewSwitch: View {
    let model: AgentModel

    var body: some View {
        Picker(
            "Show", selection: Binding { model.review != nil } set: { model.showChanges($0) }
        ) {
            Text("Conversation").tag(false)
            Text("Changes").tag(true)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
    }
}

/// An agent's changes: its files, the selected one's hunks, and what to do
/// with the branch.
struct ReviewView: View {
    let review: ReviewModel
    /// What else went wrong with the session, which the reply box would say.
    let error: String?
    let theme: Theme

    var body: some View {
        VStack(spacing: 0) {
            Text(verbatim: PlainLine.shown(review.error ?? review.summary)).font(hint)
                .foregroundStyle(Color(hex: review.error == nil ? theme.text3 : theme.error))
                .lineLimit(review.error == nil ? 1 : 3).truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, ConversationList.margin).padding(.vertical, 4)
                .frame(minHeight: 40)
                .help(review.error ?? review.summary)
            line
            GeometryReader { space in
                HStack(spacing: 0) {
                    files.frame(width: min(space.size.width * 0.3, 274))
                    // Along the side that has the keys.
                    Color(hex: review.notes.isInDiff ? theme.accent : theme.surfaceHigh)
                        .frame(width: review.notes.isInDiff ? 2 : 1)
                    DiffHost(list: review.list).padding(.horizontal, 12)
                        .overlay(alignment: .topLeading) { nothing }
                }
            }
            line
            NotesStrip(notes: review.notes, theme: theme)
            footer
        }
    }

    private var line: some View { Color(hex: theme.surfaceHigh).frame(height: 1) }

    @ViewBuilder private var nothing: some View {
        if let diff = review.diff, diff.files.isEmpty, review.notes.notes.isEmpty, review.notes.draft == nil {
            Text(
                diff.uncommitted
                    ? "No changes: the files are as they were where the branch started, but not all of that is "
                        + "committed."
                    : "No changes: the branch is where it started, and nothing is uncommitted."
            )
            .font(.system(size: 14)).foregroundStyle(Color(hex: theme.text2))
            .padding(20)
        }
    }

    // MARK: Files

    private var files: some View {
        ScrollViewReader { reader in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(Array(zip(review.files, review.diff?.files ?? [])), id: \.0) { id, file in
                        row(file, isOn: id == review.selected, notes: review.notes.count(in: id))
                            .onTapGesture {
                                review.notes.leaveDiff()
                                review.select(id)
                                review.list.takeKeyboard()
                            }
                            .accessibilityAction { review.select(id) }
                    }
                }
                .padding(8)
            }
            .onChange(of: review.selected) { if let file = review.selected { reader.scrollTo(file) } }
        }
        .accessibilityLabel("Files")
    }

    private func row(_ file: Diff.File, isOn: Bool, notes: Int) -> some View {
        let tone =
            file.status == "added" || file.isNew
            ? theme.ok : file.status == "deleted" ? theme.error : theme.text3
        let path = PlainLine.shown(file.path)
        return HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(file.letter).foregroundStyle(Color(hex: tone))
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: path).foregroundStyle(Color(hex: isOn ? theme.foreground : theme.text2))
                    .truncationMode(.head)
                HStack(spacing: 8) {
                    if file.binary == true {
                        Text("binary").foregroundStyle(Color(hex: theme.text3))
                    } else {
                        Text(verbatim: "+\(file.insertions)").foregroundStyle(Color(hex: theme.ok))
                    }
                    if file.deletions > 0 {
                        Text(verbatim: "−\(file.deletions)").foregroundStyle(Color(hex: theme.error))
                    }
                    if file.uncommitted == true {
                        Text(file.isNew ? "new, not added" : "not committed")
                            .foregroundStyle(Color(hex: theme.warn))
                    }
                }
            }
            Spacer(minLength: 0)
            if notes > 0 {
                Text("◧ \(notes)").foregroundStyle(Color(hex: theme.attention)).fixedSize()
                    .accessibilityLabel(count(notes, "note"))
            }
        }
        .font(hint)
        .lineLimit(1)
        .padding(8)
        .background(isOn ? Color(hex: theme.surfaceHigh) : .clear, in: .rect(cornerRadius: 8))
        .overlay {
            if isOn, !review.notes.isInDiff { RoundedRectangle(cornerRadius: 8).strokeBorder(Color(hex: theme.accent).opacity(0.6)) }
        }
        .contentShape(.rect)
        .help(path)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isOn ? [.isButton, .isSelected] : .isButton)
    }

    // MARK: Actions

    private var footer: some View {
        VStack(alignment: .leading, spacing: 8) {
            if review.ask.isOpen {
                PullRequestCard(
                    ask: review.ask,
                    question: review.pullRequest == nil
                        ? "Push \(review.branch) to origin and open a pull request into \(review.target)?"
                        : "Push \(review.branch) to its pull request, or open a new one?",
                    unsent: review.notes.unsent,
                    theme: theme)
            }
            if let message = review.message ?? error.map({ ReviewNotice(text: $0, isError: true) }) {
                Text(verbatim: PlainLine.shown(message.text)).font(label)
                    .foregroundStyle(Color(hex: message.isError ? theme.error : theme.text2))
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.disabled)
            }
            // Beside other windows there may be room for the buttons only.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    buttons
                    Spacer(minLength: 16)
                    Text(keys).font(hint)
                        .foregroundStyle(Color(hex: theme.text3)).lineLimit(1).fixedSize()
                }
                HStack(spacing: 8) { buttons }
                Flow(spacing: 8) { buttons }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, ConversationList.margin).padding(.vertical, 12)
    }

    private var keys: String {
        guard review.notes.isInDiff else { return "j k file · Tab lines · Esc conversation" }
        return review.notes.isNotable
            ? "j k line · J K range · c note · Tab files · Esc"
            : "j k line · Tab files · notes need a hosted session · Esc"
    }

    @ViewBuilder private var buttons: some View {
        button(.merge, "Merge into \(review.target)")
        button(.rebase, "Rebase onto \(review.target)")
        if review.canPullRequest { pullRequest }
        if let opened = review.pullRequest, opened.page != nil {
            CardButton(title: "↗ PR #\(opened.number)", theme: theme) {
                review.openPullRequest()
                review.list.focus()
            }
            .fixedSize()
        }
        button(.discard, review.losses == nil ? "Discard…" : "Discard: sure?")
        button(.dismiss, "Dismiss")
    }

    private var pullRequest: some View {
        let isShown = review.ask.shown != nil
        let title =
            isShown
            ? "Pull request: sure?"
            : review.ask.isWriting
                ? "Pull request: writing…"
                // The last one may be merged or closed.
                : review.pullRequest == nil
                    ? "Pull request into \(review.target)…" : "Update or open a pull request…"
        return CardButton(title: "o  \(title)", isPrimary: isShown, theme: theme, tone: theme.accent) {
            review.act(.pullRequest)
            review.list.focus()
        }
        .disabled(review.isActing || review.isWorking || review.ask.isWriting)
        .fixedSize()
    }

    private func button(_ action: ReviewAction, _ title: String) -> some View {
        let waits = review.isWorking && (action == .merge || action == .rebase)
        return CardButton(
            title: "\(action.key)  \(title)", isPrimary: action == .merge, theme: theme, tone: theme.ok
        ) {
            review.act(action)
            review.list.focus()
        }
        .disabled(review.isActing || waits)
        .fixedSize()
    }
}

/// Shows the hunks' list, which outlives its time on screen.
private struct DiffHost: NSViewRepresentable {
    let list: DiffList

    func makeNSView(context: Context) -> NSView {
        let host = NSView()
        host.clipsToBounds = true
        return host
    }

    func updateNSView(_ host: NSView, context: Context) {
        guard list.superview !== host else { return }
        for view in host.subviews { view.removeFromSuperview() }
        list.frame = host.bounds
        list.autoresizingMask = [.width, .height]
        host.addSubview(list)
    }
}
