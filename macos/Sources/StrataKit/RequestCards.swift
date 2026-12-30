import AppKit
import SwiftUI

/// The card of a row that waits for the user, and what it is about.
struct Card {
    var model: AnyObject
    var view: AnyView
}

/// A card in the conversation's table, which needs to know its height.
final class CardHost {
    let model: AnyObject
    private let controller: NSHostingController<AnyView>

    init(_ card: Card, onHeight: @escaping (CGFloat) -> Void) {
        model = card.model
        controller = NSHostingController(
            rootView: AnyView(
                card.view
                    .fixedSize(horizontal: false, vertical: true)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
                        // Not while it is being laid out.
                        Task { onHeight(height) }
                    }
                    // Its row grows a moment later: stay at the top of it.
                    .frame(maxHeight: .infinity, alignment: .top)))
        controller.sizingOptions = []
        controller.safeAreaRegions = []
    }

    var view: NSView { controller.view }

    /// Before the table draws its rows again: a field in it that has the
    /// keyboard has it after too.
    func keepKeyboard() {
        guard let holder = view.window?.firstResponder as? NSView, holder.isDescendant(of: view) else {
            return
        }
        (model as? RequestModel)?.takesKeyboard = true
    }

    func height(in width: CGFloat) -> CGFloat {
        controller.sizeThatFits(in: NSSize(width: width, height: 0)).height.rounded(.up)
    }
}

private let hint = Font.system(size: 12, design: .monospaced)
private let label = Font.system(size: 13, weight: .medium)

private struct CardBox<Content: View>: View {
    let theme: Theme
    @ViewBuilder let content: Content

    var body: some View {
        let tone = Color(hex: theme.attention)
        VStack(alignment: .leading, spacing: 8) { content }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(tone.opacity(0.07), in: .rect(cornerRadius: 12))
            .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(tone) }
            .accessibilityElement(children: .contain)
    }
}

/// A button of a card: the system's, in the card's colour when it is the one
/// to press.
struct CardButton: View {
    let title: String
    var isPrimary = false
    let theme: Theme
    /// Mauve, unless it is about something else.
    var tone: String?
    let action: () -> Void
    @Environment(\.appearsActive) private var isActive
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        if isPrimary {
            Button(action: press) {
                // The system draws it grey while the window is not in front.
                Text(title).fontWeight(.semibold)
                    .foregroundStyle(Color(hex: isActive ? theme.background : theme.foreground))
                    .opacity(isEnabled ? 1 : 0.5)
            }
            .buttonStyle(.borderedProminent)
            .tint(Color(hex: tone ?? theme.attention))
        } else {
            Button(title, action: press).buttonStyle(.bordered)
        }
    }

    private func press() {
        // The second click of two is not for the card that came up under it.
        if let event = NSApp.currentEvent, event.type == .leftMouseUp, event.clickCount > 1 { return }
        action()
    }
}

/// Puts its views in rows, as many as they need.
struct Flow: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let (_, size) = place(subviews, in: proposal.width ?? .infinity)
        return CGSize(width: proposal.width ?? size.width, height: size.height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        for (view, frame) in zip(subviews, place(subviews, in: bounds.width).0) {
            view.place(
                at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY),
                proposal: ProposedViewSize(frame.size))
        }
    }

    private func place(_ views: Subviews, in width: CGFloat) -> ([CGRect], CGSize) {
        var frames: [CGRect] = []
        var x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0, widest: CGFloat = 0
        for view in views {
            var size = view.sizeThatFits(.unspecified)
            // A label longer than the card wraps.
            if size.width > width { size = view.sizeThatFits(ProposedViewSize(width: width, height: nil)) }
            if x > 0, x + size.width > width {
                x = 0
                y += line + spacing
                line = 0
            }
            frames.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            x += size.width + spacing
            widest = max(widest, x - spacing)
            line = max(line, size.height)
        }
        return (frames, CGSize(width: widest, height: y + line))
    }
}

// MARK: Requests

struct RequestCard: View {
    @Bindable var model: RequestModel
    let theme: Theme
    let onKey: (NSEvent) -> Void
    @FocusState private var isReasonFocused: Bool

    private var request: Item.Request { model.request }

    var body: some View {
        CardBox(theme: theme) {
            Text(heading).font(.system(size: 13, weight: .semibold))
                .foregroundStyle(Color(hex: theme.attention))
                .accessibilityAddTraits(.isHeader)
            ForEach(Array(details.enumerated()), id: \.offset) { _, line in
                note(line, theme.text2)
            }
            switch model.kind {
            case .question: questions
            case .plan where !model.isTextOpen: inputNotes
            default: input
            }
            buttons
            if model.isGivingReason { reason }
            if let error = model.error { note(error, theme.error) }
        }
    }

    private var heading: String {
        let helper = request.subagent == true ? " (from a helper agent)" : ""
        return switch model.kind {
        case .design: "Wants to show a design"
        case .plan: model.isOwnDesign ? "Design ready for approval" : "Plan ready for approval"
        case .question: "Question" + helper
        case .permission: "Permission: \(request.tool ?? "")" + helper
        }
    }

    private var details: [String] {
        let lines: [String?] =
            switch model.kind {
            case .question: []
            case .plan: [plan]
            case .permission, .design:
                [
                    request.title, request.description,
                    request.blockedPath.map { "Outside the allowed directories: " + $0 },
                    request.decisionReason,
                ]
            }
        return lines.compactMap(\.self).filter { !$0.isEmpty }
    }

    private var plan: String {
        let name = ((model.planPath ?? "") as NSString).lastPathComponent
        let shown = model.shownPlan
        return [
            model.isOwnDesign ? "◧ " + name : request.summary ?? "",
            model.isOwnDesign ? shown.map { "rev \($0.rev)" } : nil,
            model.hidesPage ? nil : "shown in the design window",
        ].compactMap(\.self).joined(separator: " · ")
    }

    private func note(_ text: String, _ color: String) -> some View {
        Text(verbatim: text).font(label).foregroundStyle(Color(hex: color))
            .fixedSize(horizontal: false, vertical: true)
    }

    private func small(_ text: String, _ color: String) -> some View {
        Text(verbatim: text).font(hint).foregroundStyle(Color(hex: color))
            .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: What it runs

    @ViewBuilder private var input: some View {
        let shown = model.shown
        InputText(
            text: InputText.text(shown.main, shown.rest, RowStyle(theme)), style: RowStyle(theme),
            most: model.kind == .plan ? 480 : 320, onKey: onKey)
        inputNotes
    }

    /// What is said of the input, also of a plan that is read as a page.
    @ViewBuilder private var inputNotes: some View {
        if request.truncated == true {
            HStack(spacing: 8) {
                note(cutShort, model.isWhole ? theme.text3 : theme.warn)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if model.full == nil {
                    CardButton(title: model.isFetching ? "Fetching…" : "Show full input", theme: theme) {
                        model.fetch()
                    }
                    .disabled(model.isFetching)
                }
            }
        }
        if let extra = model.planExtra { small("Approving also allows:\n" + extra, theme.warn) }
        if model.hidesText {
            let what = "characters that don't show (zero-width, direction or control characters)"
            note(
                model.kind == .plan
                    ? "The plan has \(what), so what is shown is not all of what the agent reads."
                    : "The input has \(what), so what is shown is not all of what runs. Allow is not "
                        + "offered. Deny, or hand the session off to a terminal.",
                theme.warn)
        }
    }

    private var cutShort: String {
        let isPlan = model.kind == .plan
        guard let full = model.full else {
            let cut =
                isPlan
                ? "The plan was cut short. See it in full before approving."
                : "The input above was cut short; the tool runs with all of it. See it in full before "
                    + "allowing."
            return cut + (model.fetchError.map { " " + $0 } ?? "")
        }
        if model.isMissing {
            return "The whole \(isPlan ? "plan" : "input") is not in the transcript, so "
                + "\(isPlan ? "Approve" : "Allow") is not offered. Deny, or hand the session off to a terminal."
        }
        if full.truncated == true {
            return "Too large to show in full here, so \(isPlan ? "Approve" : "Allow") is not offered. "
                + "Deny, or hand the session off to a terminal."
        }
        return isPlan ? "Showing the full plan." : "Showing the full input."
    }

    // MARK: Questions

    @ViewBuilder private var questions: some View {
        ForEach(Array(model.questions.enumerated()), id: \.offset) { index, question in
            VStack(alignment: .leading, spacing: 4) {
                let header = question.header.map { $0.isEmpty ? "" : $0 + ": " } ?? ""
                Text(
                    verbatim: header + (question.question ?? "")
                        + (question.multiSelect == true ? " (pick any)" : "")
                )
                .font(.system(size: 14)).foregroundStyle(Color(hex: theme.foreground))
                .fixedSize(horizontal: false, vertical: true)
                Flow {
                    ForEach(Array((question.options ?? []).enumerated()), id: \.offset) { _, option in
                        let isChosen = model.choices[index].contains(option.label)
                        CardButton(title: option.label, isPrimary: isChosen, theme: theme) {
                            model.choose(option.label, of: index)
                        }
                        .help(option.description ?? "")
                        .accessibilityAddTraits(isChosen ? .isSelected : [])
                    }
                }
                .disabled(model.isAnswering)
            }
        }
        if model.isOneQuestion { small("Or type an answer in the reply box.", theme.text3) }
    }

    // MARK: Answers

    @ViewBuilder private var buttons: some View {
        if model.kind == .plan, let approval = model.approval, !approval.custom {
            HStack(spacing: 12) {
                Text("then:")
                Toggle("open a PR", isOn: followUp(\.pullRequest))
                Toggle("code review", isOn: followUp(\.codeReview))
            }
            .toggleStyle(.checkbox)
            .font(hint)
            .foregroundStyle(Color(hex: theme.text3))
        }
        let what = model.isOwnDesign ? "design" : "plan"
        let notes = model.notes.count
        if notes > 0 {
            small(
                "\(notes == 1 ? "1 note" : "\(notes) notes") on the \(what). "
                    + "\(model.isOwnDesign ? "Keep designing" : "Keep planning") sends them with your reply; Approve sends them with the approval.", theme.text3)
        }
        if let why = model.whyNot { small(why, theme.text3) }
        Flow {
            switch model.kind {
            case .plan:
                if model.hidesPage {
                    CardButton(title: "Show \(what)", theme: theme) { model.showPlan() }
                }
                CardButton(
                    title: "Approve" + (notes == 0 ? " " + what : AgentModel.with(notes: notes)), isPrimary: true,
                    theme: theme
                ) { model.onPlan(true) }
                    .disabled(!model.canApprove)
                CardButton(title: model.isOwnDesign ? "Keep designing" : "Keep planning", theme: theme) {
                    model.onPlan(false)
                }
                if model.planPath != nil, model.hasPlanText {
                    CardButton(title: model.isTextOpen ? "Hide text" : "Plan as text", theme: theme) {
                        model.toggleText()
                    }
                }
            case .permission:
                CardButton(title: "Allow", isPrimary: true, theme: theme) { model.allow() }
                    .disabled(!model.isSeenInFull)
                if request.canAlwaysAllow == true {
                    CardButton(title: "Always allow", theme: theme) { model.allow(always: true) }
                        .disabled(!model.isSeenInFull)
                }
                CardButton(title: "Deny", theme: theme) { model.deny() }
                CardButton(title: "Deny and say why…", theme: theme) {
                    model.giveReason()
                    isReasonFocused = true
                }
            case .question:
                if model.takesChoices {
                    CardButton(title: "Send answers", isPrimary: true, theme: theme) { model.sendChoices() }
                        .disabled(!model.hasChosen)
                }
                CardButton(title: "Dismiss", theme: theme) { model.deny() }
            case .design:
                CardButton(title: "Open", isPrimary: true, theme: theme) { model.open() }
                CardButton(title: "Dismiss", theme: theme) { model.deny() }
            }
        }
        .disabled(model.isAnswering)
    }

    private func followUp(_ which: WritableKeyPath<Approval, Bool>) -> Binding<Bool> {
        Binding {
            model.approval?[keyPath: which] ?? false
        } set: {
            model.approval?[keyPath: which] = $0
        }
    }

    private var reason: some View {
        TextField("Why not? The agent reads this. Enter denies, Esc cancels.", text: $model.reason)
            .textFieldStyle(.roundedBorder)
            .font(.system(size: 14))
            .focused($isReasonFocused)
            .onSubmit { model.denyWithReason() }
            .onExitCommand { model.dropReason() }
            // It appears again with each new width of the window, and must
            // not take the keyboard from the reply box then.
            .onAppear {
                if model.takesKeyboard { isReasonFocused = true }
                model.takesKeyboard = false
            }
            .accessibilityLabel("Why not?")
    }
}

/// What a tool runs with, as plain text that can be selected. It scrolls once
/// it is long.
struct InputText: NSViewRepresentable {
    let text: NSAttributedString
    let style: RowStyle
    let most: CGFloat
    let onKey: (NSEvent) -> Void

    final class Coordinator {
        var text = NSAttributedString()
        var measured: (width: CGFloat, height: CGFloat)?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> InputScroll {
        let view = RowTextView.make()
        view.isVerticallyResizable = true
        view.autoresizingMask = [.width]
        view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        view.selectedTextAttributes = [
            .backgroundColor: style.accent, .foregroundColor: style.background,
        ]
        view.setAccessibilityLabel("Input")
        let scroll = InputScroll()
        scroll.documentView = view
        scroll.drawsBackground = false
        // Always there when there is more: what is allowed is all of it.
        scroll.scrollerStyle = .legacy
        return scroll
    }

    func updateNSView(_ scroll: InputScroll, context: Context) {
        guard let view = scroll.documentView as? RowTextView else { return }
        view.onKey = onKey
        guard text != context.coordinator.text else { return }
        context.coordinator.text = text
        context.coordinator.measured = nil
        view.textStorage?.setAttributedString(text)
    }

    func sizeThatFits(_ size: ProposedViewSize, nsView: InputScroll, context: Context) -> CGSize? {
        guard let width = size.width, width > 0, width.isFinite else { return nil }
        if context.coordinator.measured?.width != width {
            let height = Ruler(context.coordinator.text, width: width).size.height
            context.coordinator.measured = (width, height)
        }
        return CGSize(width: width, height: min(most, context.coordinator.measured?.height ?? 0))
    }

    static func text(
        _ main: String, _ rest: [RequestModel.Field], _ style: RowStyle
    ) -> NSAttributedString {
        let layout = NSMutableParagraphStyle()
        layout.lineBreakMode = .byCharWrapping
        let text = NSMutableAttributedString()
        func add(_ string: String, _ color: NSColor) {
            text.append(
                NSAttributedString(
                    string: string,
                    attributes: [.font: style.hint, .foregroundColor: color, .paragraphStyle: layout]))
        }
        add(main, style.foreground)
        for field in rest {
            // In a colour of its own: a value can hold a line like it.
            add("\n\(field.name)\n", style.accent)
            add(field.value, style.text2)
        }
        return text
    }
}

/// Scrolls the conversation when it has nothing to scroll itself.
final class InputScroll: NSScrollView {
    private var passes = false

    override func layout() {
        super.layout()
        let overflows = (documentView?.frame.height ?? 0) > bounds.height + 1
        if hasVerticalScroller != overflows { hasVerticalScroller = overflows }
    }

    override func scrollWheel(with event: NSEvent) {
        if event.phase == .began || event.phase == .mayBegin || event.phase == [] && event.momentumPhase == [] {
            let height = documentView?.frame.height ?? 0
            let place = contentView.bounds
            let isUp = event.scrollingDeltaY > 0
            passes =
                height <= place.height + 1 || (isUp ? place.minY <= 0 : place.maxY >= height - 1)
                    && event.scrollingDeltaY != 0
        }
        if passes {
            superview?.enclosingScrollView?.scrollWheel(with: event)
        } else {
            super.scrollWheel(with: event)
        }
    }
}

// MARK: Held messages

struct HeldCard: View {
    let model: HeldModel
    let theme: Theme

    var body: some View {
        CardBox(theme: theme) {
            Text(verbatim: "✉\u{FE0E} Message from \(model.held.from ?? "another session") is held")
                .font(.system(size: 13, weight: .semibold)).lineLimit(1)
                .foregroundStyle(Color(hex: theme.attention))
                .accessibilityAddTraits(.isHeader)
            Text(verbatim: model.why).font(label).foregroundStyle(Color(hex: theme.text2))
                .fixedSize(horizontal: false, vertical: true)
            Flow {
                CardButton(
                    title: model.isDelivering ? "Delivering…" : "Deliver", isPrimary: true, theme: theme
                ) { model.deliver() }
                .disabled(model.isDelivering || !model.canDeliver)
                CardButton(title: "Leave held", theme: theme) { model.onLeave() }
            }
            if let failure = model.failure {
                Text(verbatim: failure).font(label).foregroundStyle(Color(hex: theme.warn))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}
