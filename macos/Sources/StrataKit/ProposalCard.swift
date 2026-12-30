import AppKit
import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)

/// What waits for the user above the reply box. One at a time: a proposal
/// closes when its conversation asks for something else. Then how that ended.
struct CardDock: View {
    let model: AgentModel
    let theme: Theme
    /// The window has no room for a receipt above a card.
    let isLow: Bool

    var body: some View {
        if let ask = model.ask {
            AskCard(ask: ask, model: model, theme: theme)
                .id(ObjectIdentifier(ask))
                .padding(.horizontal, ConversationList.margin)
                .padding(.bottom, 8)
        } else if let card = model.card {
            if !isLow { ReceiptCards(model: model, theme: theme) }
            ProposalCard(card: card, model: model, theme: theme, hasReceipts: isLow)
                .id(ObjectIdentifier(card))
                .padding(.horizontal, ConversationList.margin)
                .padding(.bottom, 8)
        } else {
            ReceiptCards(model: model, theme: theme)
        }
    }
}

/// A proposed session, edited in place before anything is created
/// (shell/agents/ProposalCard.qml).
struct ProposalCard: View {
    private enum Field: Int, CaseIterable { case title, branch, brief }

    private final class Views {
        var all: [Field: NSView] = [:]
    }

    @Bindable var card: ProposalModel
    let model: AgentModel
    let theme: Theme
    /// It has the receipts beside it, above its fields.
    let hasReceipts: Bool
    @State private var focused: Field?
    @State private var briefHeight: CGFloat = 17
    /// Of the fields and what is above them.
    @State private var height: CGFloat = 0
    /// What the window has for that.
    @State private var room = CGFloat.infinity
    @State private var views = Views()

    private static let line: CGFloat = 17
    /// Half a line shows that there is more.
    private static let mostLines: CGFloat = 10.5

    private var isIntake: Bool { if case .intake = card.source { true } else { false } }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            // Scrolls in a low window, where the reply box and the buttons
            // stay.
            ScrollViewReader { reader in
                ScrollView {
                    VStack(spacing: 0) {
                        if hasReceipts { ReceiptCards(model: model, theme: theme, isInCard: true).id("receipts") }
                        details
                    }
                    .onGeometryChange(for: CGFloat.self, of: \.size.height) { height = $0 }
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(minHeight: min(height, 40), maxHeight: height)
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { room = $0 }
                .onChange(of: focused) { if let focused { reader.scrollTo(focused) } }
                .onChange(of: model.receipts.github) { reader.scrollTo("receipts", anchor: .top) }
                .onChange(of: model.receipts.message) { reader.scrollTo("receipts", anchor: .top) }
            }
            if let newer = card.newer { choice(newer) }
            if let taker = model.issues.taker(of: card) {
                Text(verbatim: "“\(taker.title ?? "A session")” is already at work on this issue.")
                    .font(.system(size: 13, weight: .medium)).foregroundStyle(Color(hex: theme.warn))
            }
            buttons
            if let error = card.error {
                Text(verbatim: error).font(.system(size: 13, weight: .medium))
                    .foregroundStyle(Color(hex: theme.error))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .lineLimit(1)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Color(hex: theme.surface), in: .rect(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Color(hex: theme.accent)) }
        .accessibilityElement(children: .contain)
    }

    private var details: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                Text(
                    verbatim: card.issue.map { "From issue #\($0.number)" }
                        ?? (isIntake ? "Proposed session" : "Proposed session · from this session")
                )
                    .font(.system(size: 13, weight: .semibold)).foregroundStyle(Color(hex: theme.accent))
                    .fixedSize()
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
                if let issue = card.issue {
                    PlainLink(title: "open on GitHub ↗", theme: theme) { model.browse(issue) }.font(hint)
                }
                Text(card.issue == nil ? "nothing is created until Start" : "· nothing is created until Start")
                    .font(hint).foregroundStyle(Color(hex: theme.text3))
            }
            row("title") { field(.title, $card.title) }
            row("branch") { field(.branch, $card.branch) }
            row("brief", alignment: .top) { field(.brief, $card.brief) }
            row("model") {
                MenuButton(menu: models) { chip(AgentStatus.model(shownModel), isHovered: $0) }
                    .accessibilityLabel("Model: \(AgentStatus.model(shownModel))")
            }
            row("mode") { mode }
        }
    }

    private func row(
        _ label: String, alignment: VerticalAlignment = .center, @ViewBuilder _ content: () -> some View
    ) -> some View {
        HStack(alignment: alignment, spacing: 12) {
            Text(label).font(hint).foregroundStyle(Color(hex: theme.text3))
                .frame(width: 52, alignment: .leading)
                .padding(.top, alignment == .top ? 8 : 0)
            HStack(spacing: 12) { content() }.frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    // MARK: Fields

    private func field(_ field: Field, _ text: Binding<String>) -> some View {
        let isBrief = field == .brief
        let height = isBrief ? min(briefHeight, mostBrief) : Self.line
        return CardField(
            label: "\(field)".capitalized, text: text, height: isBrief ? $briefHeight : nil,
            font: field == .branch
                ? .monospacedSystemFont(ofSize: 13, weight: .regular) : .systemFont(ofSize: 14),
            isReadOnly: !card.isIdle, style: RowStyle(theme), onKey: { press($0, in: field) },
            onFocusChange: { isFocused in
                if isFocused { focused = field } else if focused == field { focused = nil }
                card.hasKeyboard = isFocused
            },
            onReady: { views.all[field] = $0 }
        )
        .frame(height: height)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(Color(hex: theme.background), in: .rect(cornerRadius: 8))
        .overlay {
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(Color(hex: focused == field ? theme.accent : theme.surfaceHigh))
        }
        .id(field)
    }

    /// All of the field is in sight in a low window too, or what is typed
    /// would not be.
    private var mostBrief: CGFloat { min(Self.line * Self.mostLines, max(Self.line * 1.5, room - 16)) }

    private func press(_ key: CardField.Key, in field: Field) {
        switch key {
        case .submit: start(inBackground: false)
        case .submitInBackground: start(inBackground: true)
        case .escape: model.escape(from: card)
        case .next, .previous:
            let next = Field(rawValue: field.rawValue + (key == .next ? 1 : -1))
            if let view = next.flatMap({ views.all[$0] }) {
                view.window?.makeFirstResponder(view)
            } else {
                model.onFocus()
            }
        }
    }

    private func start(inBackground: Bool) { Task { await model.start(card, inBackground: inBackground) } }

    // MARK: Model and mode

    private var shownModel: String? { card.model ?? model.projectModel }

    private func models() -> NSMenu {
        let proposedAt = card.proposal.proposedAt
        return ChoiceMenus(model: model).models(Choices.models, current: shownModel ?? "default") {
            card.choose(model: $0 == model.projectModel ?? "default" ? nil : $0, for: proposedAt)
        }
    }

    @ViewBuilder private var mode: some View {
        if card.isPlan {
            Button { card.isPlan = false } label: {
                chip(card.proposal.mode == "plan" ? "Plan · proposed" : "Plan", isHovered: false)
            }
            .buttonStyle(.plain)
            about("designs first; builds once you approve · click for the project's default")
        } else {
            let name = model.projectMode.map { Choices.mode($0).label } ?? "Claude Code's settings"
            MenuButton(menu: ChoiceMenus(model: model).defaultModes) { chip(name, isHovered: $0) }
                .accessibilityLabel("Permission mode: \(name)")
            about("the project's default for new sessions" + (isIntake ? " · not this conversation" : ""))
            Spacer(minLength: 0)
            CardButton(title: "design first", theme: theme) { if card.isIdle { card.isPlan = true } }
                .controlSize(.small)
                .fixedSize()
        }
    }

    private func about(_ text: String) -> some View {
        Text(text).font(hint).foregroundStyle(Color(hex: theme.text3)).help(text)
    }

    private func chip(_ text: String, isHovered: Bool) -> some View {
        Text(verbatim: text).font(hint)
            .foregroundStyle(Color(hex: isHovered ? theme.foreground : theme.text2))
            .padding(.horizontal, 8).padding(.vertical, 2)
            .background(isHovered ? Color(hex: theme.surfaceHigh) : .clear, in: .rect(cornerRadius: 4))
            .overlay { RoundedRectangle(cornerRadius: 4).strokeBorder(Color(hex: theme.surfaceHigh)) }
            .fixedSize()
    }

    // MARK: Buttons

    /// Another was proposed while this one was being edited.
    private func choice(_ newer: Proposal) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: "There is a newer proposal, “\(newer.title)”. Start waits until you choose.")
                .font(.system(size: 13, weight: .medium)).foregroundStyle(Color(hex: theme.warn))
                .lineLimit(2).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                CardButton(title: "Show the newer one", theme: theme) { card.takeNewer() }
                    .help("What you edited here goes")
                CardButton(title: "Keep mine", theme: theme) { card.keepEdits() }
            }
            .controlSize(.small)
            .disabled(!card.isIdle)
        }
    }

    private var buttons: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                buttons(withKeys: true)
                Spacer(minLength: 16)
                Text(card.issue == nil ? "brief editable in place" : "built from the issue · editable in place").font(hint).foregroundStyle(Color(hex: theme.text3)).fixedSize()
            }
            HStack(spacing: 8) { buttons(withKeys: true) }
            HStack(spacing: 8) { buttons(withKeys: false) }
        }
    }

    @ViewBuilder private func buttons(withKeys: Bool) -> some View {
        Group {
            CardButton(
                title: card.isStarting ? "Starting…" : withKeys ? "Start  Cmd+Enter" : "Start",
                isPrimary: true, theme: theme, tone: theme.accent
            ) { start(inBackground: false) }
            .disabled(!card.isReady)
            CardButton(
                title: withKeys ? "In background  Cmd+Shift+Enter" : "In background", theme: theme
            ) { start(inBackground: true) }
            .disabled(!card.isReady)
            // The conversation that filed it goes on beside it.
            if card.issue == nil || !model.isBlankIntake {
                CardButton(title: "Keep talking", theme: theme) { model.onFocus() }
            } else {
                CardButton(title: "Talk it through", theme: theme) { model.talk(through: card) }
                    .disabled(!card.isIdle)
            }
            if isIntake, card.issue == nil {
                CardButton(title: "Park", theme: theme) { model.parkIntake() }
                    .disabled(!card.isIdle || !model.canEndIntake)
            } else {
                CardButton(title: "Close", theme: theme) { model.close(card) }.disabled(!card.isIdle)
            }
        }
        .fixedSize()
    }
}
