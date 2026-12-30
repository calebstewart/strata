import AppKit
import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)
private let label = Font.system(size: 13, weight: .medium)

/// A GitHub change, or a message to a session, that intake asks to post or
/// send in the user's name: all of it, before anything goes
/// (shell/agents/GithubWriteCard.qml, MessageCard.qml).
struct AskCard: View {
    private enum Field: Int { case title, text }

    private final class Views {
        var all: [Field: NSView] = [:]
    }

    @Bindable var ask: AskModel
    let model: AgentModel
    let theme: Theme
    @State private var focused: Field?
    @State private var titleHeight: CGFloat = 17
    @State private var textHeight: CGFloat = 17
    /// Of what scrolls in a low window, and what the window has for it.
    @State private var height: CGFloat = 0
    @State private var room = CGFloat.infinity
    @State private var views = Views()

    private static let line: CGFloat = 17
    /// Half a line shows that there is more.
    private static let mostLines: CGFloat = 10.5

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            // The buttons and the reply box stay.
            ScrollViewReader { reader in
                ScrollView {
                    details.onGeometryChange(for: CGFloat.self, of: \.size.height) { height = $0 }
                }
                .scrollBounceBehavior(.basedOnSize)
                .scrollIndicatorsFlash(onAppear: true)
                .frame(minHeight: min(height, 36), maxHeight: height)
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { room = $0 }
                .onChange(of: focused) { if let focused { reader.scrollTo(focused) } }
            }
            if let gone = ask.gone { note(gone, theme.warn) }
            buttons
            if let error = ask.error { note(error, theme.error) }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Color(hex: theme.surface), in: .rect(cornerRadius: 12))
        .overlay {
            RoundedRectangle(cornerRadius: 12)
                .strokeBorder(Color(hex: ask.gone == nil ? theme.accent : theme.surfaceHigh))
        }
        // Another tab may have been shown until now.
        .onAppear { ask.arrived = .now }
        .accessibilityElement(children: .contain)
    }

    private func note(_ text: String, _ color: String) -> some View {
        Text(verbatim: text).font(label).foregroundStyle(Color(hex: color))
            .fixedSize(horizontal: false, vertical: true)
    }

    private var details: some View {
        VStack(alignment: .leading, spacing: 8) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    title.fixedSize()
                    Spacer(minLength: 0)
                    promise.fixedSize()
                }
                VStack(alignment: .leading, spacing: 4) {
                    title.fixedSize(horizontal: false, vertical: true)
                    promise
                }
            }
            if let write = ask.write {
                change(write)
            } else if let message = ask.message {
                self.message(message)
            }
            if ask.hidden > 0 {
                Text(
                    ask.hidden == 1
                        ? "1 character that cannot be seen was taken out."
                        : "\(ask.hidden) characters that cannot be seen were taken out."
                )
                .font(hint).foregroundStyle(Color(hex: theme.warn))
                .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var title: some View {
        Text(verbatim: heading).font(.system(size: 13, weight: .semibold))
            .foregroundStyle(Color(hex: theme.accent))
            .accessibilityAddTraits(.isHeader)
    }

    private var promise: some View {
        Text(ask.message == nil ? "nothing is posted until you approve" : "nothing is sent until you press Send")
            .font(hint).foregroundStyle(Color(hex: theme.text3))
    }

    private var heading: String {
        guard let write = ask.write else { return "Message session" }
        let what =
            switch write.action {
            case .create: "File issue"
            case .update: "Edit issue #\(write.issue?.number ?? 0)"
            case .close: "Close as duplicate"
            case nil: "GitHub change"
            }
        return "\(what) · \(write.repo)"
    }

    private func row(
        _ name: String, isField: Bool = false, @ViewBuilder _ content: () -> some View
    ) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Text(name).font(hint).foregroundStyle(Color(hex: theme.text3))
                .frame(width: 60, alignment: .leading)
                .padding(.top, isField ? 8 : 0)
            VStack(alignment: .leading, spacing: 4) { content() }
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func plain(_ text: String, _ color: String) -> some View {
        Text(verbatim: text).font(.system(size: 14)).foregroundStyle(Color(hex: color))
            .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: A GitHub change

    @ViewBuilder private func change(_ write: GithubWrite) -> some View {
        switch write.action {
        case .create:
            row("title", isField: true) { field(.title, $ask.title) }
            if !ask.labels.isEmpty {
                row("labels") {
                    Flow(spacing: 4) {
                        ForEach(ask.labels, id: \.self) { name in
                            Button { ask.remove(label: name) } label: { chip("\(name)  ×", theme.foreground) }
                                .buttonStyle(.plain)
                                .help("Leave this label out")
                                .accessibilityLabel("Remove label \(name)")
                        }
                    }
                    .disabled(!ask.isIdle)
                }
            }
            row("body", isField: true) { field(.text, $ask.text) }
        case .update:
            if let issue = write.issue { row("now") { item(issue) } }
            if ask.hasTitle {
                row("title", isField: true) {
                    plain(write.issue?.title ?? "", theme.error).strikethrough()
                        .padding(.horizontal, 12).padding(.top, 8)
                        .accessibilityLabel("Old title: \(write.issue?.title ?? "")")
                    field(.title, $ask.title)
                }
            }
            if write.labels != nil {
                row("labels") {
                    Flow(spacing: 4) {
                        ForEach(write.labelChanges, id: \.name) { change in
                            switch change.change {
                            case .kept: chip(change.name, theme.foreground)
                            case .added: chip("+ \(change.name)", theme.ok)
                            case .removed:
                                chip("− \(change.name)", theme.error, isStruck: true)
                                    .accessibilityLabel("Removes label \(change.name)")
                            }
                        }
                    }
                }
            }
            if ask.hasText { row("new body", isField: true) { field(.text, $ask.text) } }
        case .close:
            if let target = write.target { row("close") { item(target) } }
            if let original = write.original { row("dup of") { item(original) } }
            row("posts") {
                Text(verbatim: write.comment ?? "").font(.system(size: 14, design: .monospaced))
                    .foregroundStyle(Color(hex: theme.text2)).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                Text(
                    write.target?.pull == true
                        ? "then closes the pull request (its branch stays)"
                        : "then closes the issue as a duplicate"
                )
                .font(hint).foregroundStyle(Color(hex: theme.text3))
                .fixedSize(horizontal: false, vertical: true)
            }
        case nil:
            note("This version of Strata cannot show this change, so it can only be declined.", theme.warn)
        }
    }

    private func item(_ item: GithubWrite.Item) -> some View {
        plain(
            "#\(item.number)  \(item.state)  \(item.title)" + (item.pull == true ? "  (pull request)" : ""),
            theme.foreground)
    }

    private func chip(_ text: String, _ color: String, isStruck: Bool = false) -> some View {
        Text(verbatim: text).font(hint).strikethrough(isStruck).foregroundStyle(Color(hex: color))
            .padding(.horizontal, 8).padding(.vertical, 2)
            .background(Color(hex: theme.surfaceHigh), in: .rect(cornerRadius: 4))
            .contentShape(.rect)
    }

    // MARK: A message

    @ViewBuilder private func message(_ message: IntakeMessage) -> some View {
        row("to") {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    recipient(isWhole: true)
                    Spacer(minLength: 4)
                    change(of: message)
                }
                HStack(alignment: .top, spacing: 8) {
                    recipient(isWhole: false)
                    Spacer(minLength: 4)
                    change(of: message)
                }
            }
        }
        row("message", isField: true) {
            field(.text, $ask.text)
            Text(verbatim: "strata adds: \(message.mark)").font(hint).foregroundStyle(Color(hex: theme.text3))
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func recipient(isWhole: Bool) -> some View {
        let target = ask.target
        let name = Text(verbatim: target?.title ?? "").font(.system(size: 14))
            .foregroundStyle(Color(hex: theme.foreground))
        let branch = Text(verbatim: target?.branch ?? "").font(hint).foregroundStyle(Color(hex: theme.text3))
        return HStack(alignment: isWhole ? .center : .top, spacing: 8) {
            Mark(color: color(of: target)).padding(.top, isWhole ? 0 : 4)
            if isWhole {
                name.fixedSize()
                branch.fixedSize()
            } else {
                VStack(alignment: .leading, spacing: 2) {
                    name
                    branch
                }
                .fixedSize(horizontal: false, vertical: true)
            }
            if target?.terminal == true {
                Text("terminal").font(hint).foregroundStyle(Color(hex: theme.text3))
                    .padding(.horizontal, 4)
                    .overlay { RoundedRectangle(cornerRadius: 4).strokeBorder(Color(hex: theme.surfaceHigh)) }
                    .fixedSize()
            }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private func change(of message: IntakeMessage) -> some View {
        if message.targets.count > 1, ask.isIdle {
            MenuButton(menu: { targets(of: message) }) { isHovered in
                Text("change…").font(hint)
                    .foregroundStyle(Color(hex: isHovered ? theme.foreground : theme.text3))
            }
            .fixedSize()
            .accessibilityLabel("Send it to another session")
        }
    }

    /// The project's open sessions. It stays the menu of this card, should
    /// another come up behind it.
    private func targets(of message: IntakeMessage) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        for target in message.targets {
            let about = [target.branch ?? "", target.terminal == true ? "terminal" : "", state(of: target)]
            let choice = Choice(
                value: target.agent, label: target.title.isEmpty ? target.agent : target.title,
                about: about.filter { !$0.isEmpty }.joined(separator: " · "))
            menu.addItem(
                Pick.item(choice, isOn: target.agent == ask.recipient) { [ask] in ask.choose(target.agent) })
        }
        return menu
    }

    private func state(of target: IntakeMessage.Target?) -> String {
        switch target.flatMap({ model.cards.states[$0.agent] }) {
        case "running": "running · takes it mid-turn"
        case "needs_permission", "waiting_input": "waiting for you"
        case nil: ""
        default: "idle"
        }
    }

    private func color(of target: IntakeMessage.Target?) -> Color {
        switch target.flatMap({ model.cards.states[$0.agent] }) {
        case "running": Color(hex: theme.ok)
        case "needs_permission", "waiting_input": Color(hex: theme.attention)
        default: Color(hex: theme.text3)
        }
    }

    // MARK: Fields

    @ViewBuilder private func field(_ field: Field, _ text: Binding<String>) -> some View {
        let isText = field == .text
        let needed = isText ? textHeight : titleHeight
        let shown = min(needed, most)
        CardField(
            label: isText ? (ask.message == nil ? "Body" : "Message") : "Title", text: text,
            height: isText ? $textHeight : $titleHeight, isParagraph: !isText, isReadOnly: !ask.isIdle,
            style: RowStyle(theme), onKey: { press($0, in: field) },
            onFocusChange: { isFocused in
                if isFocused { focused = field } else if focused == field { focused = nil }
                ask.hasKeyboard = isFocused
            },
            onReady: { views.all[field] = $0 }
        )
        .frame(height: shown)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(Color(hex: theme.background), in: .rect(cornerRadius: 8))
        .overlay {
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(Color(hex: focused == field ? theme.accent : theme.surfaceHigh))
        }
        .id(field)
        if needed > shown {
            // Blank lines at the edge would hide that there is more.
            Text("\(Int((needed / Self.line).rounded())) lines: scroll to read all of it").font(hint)
                .foregroundStyle(Color(hex: theme.warn))
        }
    }

    /// All of the field is in sight in a low window too.
    private var most: CGFloat { min(Self.line * Self.mostLines, max(Self.line * 1.5, room - 16)) }

    private func press(_ key: CardField.Key, in field: Field) {
        switch key {
        case .submit: approve()
        // Nothing here starts in the background.
        case .submitInBackground: break
        // The change is only declined with its button.
        case .escape: model.onFocus()
        case .next, .previous:
            let next = Field(rawValue: field.rawValue + (key == .next ? 1 : -1))
            if let view = next.flatMap({ views.all[$0] }), view.window != nil {
                view.window?.makeFirstResponder(view)
            } else {
                model.onFocus()
            }
        }
    }

    private func approve() { Task { await model.approve(ask) } }

    // MARK: Buttons

    private var approveTitle: String {
        if ask.isApproving { return ask.message == nil ? "Posting…" : "Sending…" }
        guard let write = ask.write else { return "Send" }
        return switch write.action {
        case .create: "File issue"
        case .update: "Save to GitHub"
        case .close: "Close #\(write.target?.number ?? 0)"
        case nil: "Approve"
        }
    }

    @ViewBuilder private var buttons: some View {
        if ask.gone != nil {
            CardButton(title: model.hasNextCard ? "Show what waits now" : "Dismiss", theme: theme) {
                model.dismiss(ask)
            }
            .help("What you typed here goes")
        } else {
            HStack(spacing: 8) {
                CardButton(
                    title: approveTitle, isPrimary: true, theme: theme,
                    tone: ask.write?.action == .close ? theme.error : theme.accent, action: approve
                )
                .disabled(!ask.isReady || !model.isConnected)
                .help(ask.hasText ? "Cmd+Enter in the card's own fields" : "")
                CardButton(title: "Decline", theme: theme) { model.decline(ask) }
                    .disabled(!ask.isIdle || !ask.isCurrent || !model.isConnected)
                Spacer(minLength: 8)
                if height > room + 1 {
                    Text("scroll to see all of it").font(hint).foregroundStyle(Color(hex: theme.warn)).lineLimit(1)
                } else if ask.message != nil {
                    Text(state(of: ask.target)).font(hint).foregroundStyle(Color(hex: theme.text3)).lineLimit(1)
                }
            }
        }
    }
}

// MARK: Receipts

/// How the last change and the last message ended, until the next prompt.
struct ReceiptCards: View {
    let model: AgentModel
    let theme: Theme
    /// It scrolls with a card.
    var isInCard = false

    var body: some View {
        let (github, message) = model.receipts
        if let github {
            card(github.text, github.ok ? theme.ok : theme.error) { actions(github) }
            // A click until now was for what was here before.
            .onAppear { model.cards.receiptArrived = .now }
        }
        if let message {
            card(message.text, color(message.status)) {
                if let agent = message.agent, message.status != "failed" { goTo(agent) }
            }
        }
    }

    private func card(
        _ text: String, _ color: String, @ViewBuilder _ actions: () -> some View
    ) -> some View {
        let text = Text(verbatim: text).font(label).foregroundStyle(Color(hex: color))
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                text.fixedSize()
                Spacer(minLength: 0)
                actions().fixedSize()
            }
            VStack(alignment: .leading, spacing: 8) {
                text.fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 12) { actions().fixedSize() }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Color(hex: theme.surface), in: .rect(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Color(hex: theme.surfaceHigh)) }
        .padding(.horizontal, isInCard ? 0 : ConversationList.margin)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
    }

    private func color(_ status: String) -> String {
        switch status {
        case "sent": theme.ok
        case "failed", "dropped": theme.error
        default: theme.text2
        }
    }

    @ViewBuilder private func actions(_ receipt: GithubReceipt) -> some View {
        if let issue = receipt.filed {
            if let session = model.session(onIssue: issue) {
                goTo(session)
            } else {
                let isOpening = model.cards.opening != nil
                CardButton(
                    title: isOpening ? "Starting…" : "Start session", isPrimary: true, theme: theme,
                    tone: theme.accent
                ) { Task { await model.openIssue(of: receipt, editing: false) } }
                .controlSize(.small)
                .disabled(isOpening || !model.isConnected)
                if !isOpening {
                    ReceiptLink(title: "edit first…", theme: theme) {
                        Task { await model.openIssue(of: receipt, editing: true) }
                    }
                }
            }
        }
        if let page = receipt.page {
            ReceiptLink(title: "open on GitHub ↗", theme: theme) { NSWorkspace.shared.open(page) }
                .help(page.absoluteString)
        }
    }

    @ViewBuilder private func goTo(_ agent: String) -> some View {
        // One in a terminal has no tab.
        if model.sessions.contains(where: { $0.id == agent }) {
            ReceiptLink(title: "go to session", theme: theme) { model.select(.agent(agent)) }
        }
    }
}

private struct ReceiptLink: View {
    let title: String
    let theme: Theme
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Text(title).font(hint).foregroundStyle(Color(hex: isHovered ? theme.foreground : theme.text3))
                .padding(.vertical, 3)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
    }
}
