import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)
private let label = Font.system(size: 13, weight: .medium)

/// The repository's open issues, under what is in flight
/// (shell/agents/IssueList.qml).
struct IssueListView: View {
    let model: AgentModel
    let theme: Theme

    private static let mostChips = 5

    private var issues: IssuesModel { model.issues }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 30)) { time in
            VStack(alignment: .leading, spacing: 8) {
                header(time.date)
                if !issues.strays.isEmpty { strays }
                if let list = issues.list {
                    chips(list)
                    if list.issues.isEmpty {
                        Text(verbatim: issues.label.map { "None labelled \(issues.name(ofChip: $0))." } ?? "No open issues.")
                            .font(label).foregroundStyle(Color(hex: theme.text3))
                    }
                    rows(list, time.date)
                    if list.total > list.issues.count {
                        PlainLink(title: "and \(list.total - list.issues.count) more on GitHub ↗", theme: theme) {
                            model.browseAllIssues()
                        }
                        .font(hint)
                    }
                } else if issues.isLoading {
                    ForEach([0.62, 0.48, 0.55], id: \.self) { width in
                        RoundedRectangle(cornerRadius: 4).fill(Color(hex: theme.surfaceHigh).opacity(0.6))
                            .frame(height: 12)
                            .containerRelativeFrame(.horizontal, alignment: .leading) { length, _ in length * width }
                    }
                    .accessibilityHidden(true)
                } else if let failure = issues.failure {
                    self.failure(failure, time.date)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, ConversationList.margin)
    }

    // MARK: The header

    private func header(_ now: Date) -> some View {
        HStack(spacing: 12) {
            Text(verbatim: "Open issues" + (issues.list.map { "  \($0.total)" } ?? ""))
                .font(.system(size: 13, weight: .semibold))
                .fixedSize()
                .accessibilityAddTraits(.isHeader)
            if let list = issues.list {
                Text(verbatim: list.repo).font(hint).truncationMode(.middle)
                Spacer(minLength: 0)
                HStack(spacing: 8) {
                    MenuButton(menu: sorts) { isHovered in
                        Text("\(issues.sort) ▾").foregroundStyle(Color(hex: isHovered ? theme.foreground : theme.text3))
                    }
                    .accessibilityLabel("Sorted by \(issues.sort)")
                    Text("·")
                    Text(issues.isLoading ? "reading…" : Self.freshness(list, now: now))
                        .foregroundStyle(Color(hex: list.stale == nil ? theme.text3 : theme.warn))
                    if !issues.isLoading, !Self.isLimited(list.stale?.reason, until: list.stale?.until, now: now) {
                        PlainLink(title: "↻", theme: theme) { issues.fetch(refresh: true) }
                            .help("Read GitHub again")
                            .accessibilityLabel("Read GitHub again")
                    }
                }
                .font(hint)
                .fixedSize()
            }
        }
        .lineLimit(1)
        .foregroundStyle(Color(hex: theme.text3))
    }

    private func sorts() -> NSMenu {
        var choices = [
            Choice(value: "updated", label: "updated", about: "Most recently updated first."),
            Choice(value: "newest", label: "newest", about: "Most recently opened first."),
            Choice(value: "oldest", label: "oldest", about: "Opened longest ago first."),
            Choice(value: "comments", label: "most comments"),
            Choice(value: "reactions", label: "most +1"),
        ]
        if issues.hasPriorities || issues.sort == "priority" {
            choices.append(
                Choice(
                    value: "priority", label: "priority",
                    about: "By their priority label, then most recently updated."))
        }
        return ChoiceMenus(model: model).menu(choices, current: issues.sort) { issues.choose(sort: $0) }
    }

    /// When GitHub was read, or why this is the list from before.
    static func freshness(_ list: IssueList, now: Date) -> String {
        let ago = "\(age(list.fetchedAt, now: now)) ago"
        return switch list.stale?.reason {
        case "rate_limited": "rate limited" + (list.stale?.until.map { " until \(clock($0))" } ?? "")
        case "unreachable": "offline · from \(ago)"
        case nil: ago
        default: "from \(ago)"
        }
    }

    static func isLimited(_ reason: String?, until: Double?, now: Date) -> Bool {
        reason == "rate_limited" && until.map { $0 > now.timeIntervalSince1970 * 1000 } ?? false
    }

    private static func clock(_ at: Double) -> String {
        Date(timeIntervalSince1970: at / 1000).formatted(date: .omitted, time: .shortened)
    }

    // MARK: Without a list

    static func text(of failure: IssuesModel.Failure) -> String {
        switch failure.reason {
        case "no_origin", "not_github":
            "This project's origin isn't on github.com, so there are no issues to list."
        case "no_token":
            "Sign in with gh auth login, or set GITHUB_TOKEN, to list this repository's issues."
        case "refused":
            "GitHub refused strata's token. It may have expired: sign in again with gh auth login."
        case "no_access":
            "GitHub doesn't show this repository's issues to this account (private, or issues are turned off)."
        case "rate_limited":
            "GitHub's rate limit is used up" + (failure.until.map { " until \(clock($0))" } ?? "") + "."
        case "unreachable": "Can't reach GitHub."
        case "old_core": "Open issues need a newer strata daemon."
        default: failure.message
        }
    }

    static func canRetry(_ failure: IssuesModel.Failure, now: Date) -> Bool {
        !failure.isForGood && failure.reason != "no_access"
            && !isLimited(failure.reason, until: failure.until, now: now)
    }

    private func failure(_ failure: IssuesModel.Failure, _ now: Date) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: Self.text(of: failure)).foregroundStyle(Color(hex: theme.text3))
                .fixedSize(horizontal: false, vertical: true)
            if Self.canRetry(failure, now: now) {
                PlainLink(title: "Try again", theme: theme, color: theme.text2) { issues.fetch(refresh: true) }
            }
        }
        .font(label)
    }

    /// The way back to a card whose issue is not listed.
    private var strays: some View {
        Flow(spacing: 8) {
            Text("Edited, and not listed here:").foregroundStyle(Color(hex: theme.warn))
            ForEach(issues.strays, id: \.self) { number in
                PlainLink(title: "#\(number)", theme: theme, color: theme.text2) { model.reopen(number) }
                    .help("Show its card as you left it")
                    .accessibilityLabel("Show the edited card of issue \(number)")
            }
        }
        .font(hint)
    }

    // MARK: The labels

    @ViewBuilder private func chips(_ list: IssueList) -> some View {
        let all = issues.chips
        if !all.isEmpty {
            let shown = all.prefix(Self.mostChips)
            let more = all.dropFirst(Self.mostChips)
            Flow(spacing: 6) {
                LabelChip(
                    title: "all", count: issues.label == nil ? list.total : nil, isOn: issues.label == nil, theme: theme
                ) { issues.choose(label: nil) }
                ForEach(shown, id: \.label.name) { chip in
                    LabelChip(
                        title: issues.name(ofChip: chip.label.name), color: theme.label(chip.label.color),
                        count: chip.count, isOn: issues.label == chip.label.name, theme: theme
                    ) { issues.choose(label: chip.label.name) }
                }
                if let label = issues.label, !shown.contains(where: { $0.label.name == label }) {
                    LabelChip(title: issues.name(ofChip: label), isOn: true, theme: theme) { issues.choose(label: nil) }
                        .help("Show every issue")
                }
                if !more.isEmpty {
                    MenuButton(menu: { menu(of: Array(more)) }) { isHovered in
                        LabelChip.face(title: "+\(more.count)", isHovered: isHovered, theme: theme)
                    }
                    .accessibilityLabel("\(more.count) more labels")
                }
            }
        }
    }

    private func menu(of chips: [IssuesModel.Chip]) -> NSMenu {
        ChoiceMenus(model: model).menu(
            chips.map { Choice(value: $0.label.name, label: "\($0.label.name)  \($0.count)") },
            current: issues.label ?? ""
        ) { issues.choose(label: $0) }
    }

    // MARK: The rows

    @ViewBuilder private func rows(_ list: IssueList, _ now: Date) -> some View {
        let common = issues.commonLabels
        let widest = "#\(list.issues.map(\.number).max() ?? 0)"
        let row = { (issue: GitHubIssue) in
            IssueRow(
                issue: issue, labels: issue.labels.filter { !common.contains($0.name) }, widest: widest, now: now,
                model: model, theme: theme
            )
            .id(IssueID(number: issue.number))
        }
        let taken = list.issues.filter { $0.taken != nil }
        VStack(spacing: 4) { ForEach(list.issues.filter { $0.taken == nil }, id: \.number, content: row) }
        if !taken.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("Taken  \(taken.count)").font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Color(hex: theme.text3))
                    .accessibilityAddTraits(.isHeader)
                    .padding(.bottom, 4)
                ForEach(taken, id: \.number, content: row)
            }
            .padding(.top, 8)
        }
    }
}

/// A row to scroll to.
struct IssueID: Hashable { var number: Int }

/// An issue: a click opens its card, or goes to what took it. Start and
/// Open ↗ take the place of its counts under the pointer.
private struct IssueRow: View {
    let issue: GitHubIssue
    let labels: [GitHubIssue.Label]
    let widest: String
    let now: Date
    let model: AgentModel
    let theme: Theme
    @State private var isHovered = false

    private static let mostLabels = 3
    /// A button's, so that the row does not grow with them.
    private static let height: CGFloat = 22

    var body: some View {
        let isSelected = model.issues.card?.issue?.number == issue.number
        HStack(alignment: .top, spacing: 12) {
            Text(verbatim: widest).hidden()
                .overlay(alignment: .leading) {
                    if isWorking {
                        Mark(color: Color(hex: theme.accent), isTurning: true)
                    } else {
                        Text(verbatim: "#\(issue.number)")
                    }
                }
                .font(hint).foregroundStyle(Color(hex: theme.text3))
                .fixedSize()
                .frame(height: Self.height)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 12) {
                    Text(verbatim: issue.title).font(.system(size: 14)).foregroundStyle(Color(hex: theme.foreground))
                        .help(issue.title)
                    Spacer(minLength: 0)
                    trailing.fixedSize()
                }
                .frame(height: Self.height)
                if issue.taken == nil, !labels.isEmpty { labelLine }
            }
        }
        .lineLimit(1)
        .opacity(issue.taken == nil ? 1 : 0.55)
        .padding(.vertical, 4)
        .contentShape(.rect)
        .background {
            RoundedRectangle(cornerRadius: 8)
                .fill(Color(hex: theme.surfaceHigh).opacity(isHovered || isSelected ? 0.5 : 0))
                .overlay(alignment: .leading) {
                    if isSelected { Color(hex: theme.accent).frame(width: 2).padding(.vertical, 8) }
                }
                .padding(.horizontal, -8)
        }
        .onTapGesture(perform: open)
        .onHover { isHovered = $0 }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction(.default, open)
        .accessibilityActions {
            if issue.taken == nil { Button("Start", action: start) }
            Button("Open on GitHub", action: browse)
            if model.issues.hasEdits(issue.number) {
                Button("Show the edited card") { model.reopen(issue.number) }
            }
        }
    }

    private var isWorking: Bool {
        model.issues.opening == issue.number || model.issues.starting.contains(issue.number)
    }

    private func open() { model.open(issue) }
    private func start() { model.quickStart(issue) }
    private func browse() { model.browse(issue.url) }

    private var agent: Agent? {
        issue.taken?.agent.flatMap { id in model.sessions.first { $0.id == id } }
    }

    private var takenBy: String? {
        guard let taken = issue.taken else { return nil }
        if let number = taken.number { return "PR #\(number) open ↗" }
        return "in flight · \(SessionState.word(agent, else: taken.state ?? ""))"
    }

    private var trailing: some View {
        HStack(spacing: 12) {
            if let takenBy {
                HStack(spacing: 6) {
                    if issue.taken?.number == nil {
                        let state = issue.taken?.state ?? ""
                        Mark(
                            color: SessionState.color(agent, else: state, theme),
                            isTurning: (agent?.state ?? state) == "running")
                    }
                    Text(verbatim: takenBy).foregroundStyle(Color(hex: theme.text2))
                }
            }
            if model.issues.hasEdits(issue.number) {
                PlainLink(title: "edited", theme: theme, color: theme.warn) { model.reopen(issue.number) }
                    .help("Show its card as you left it")
            }
            if isHovered {
                HStack(spacing: 8) {
                    if issue.taken == nil {
                        CardButton(title: "Start", isPrimary: true, theme: theme, tone: theme.accent, action: start)
                            .disabled(model.issues.opening != nil || isWorking)
                    }
                    CardButton(title: "Open ↗", theme: theme, action: browse)
                }
                .font(.system(size: 11))
                .controlSize(.small)
            } else {
                if issue.taken == nil {
                    if issue.comments > 0 { Text("💬 \(issue.comments)") }
                    if issue.plusOne > 0 { Text("+1 \(issue.plusOne)") }
                }
                if let at = issue.updatedAt { Text(age(at, now: now)) }
            }
        }
        .font(hint)
        .foregroundStyle(Color(hex: theme.text3))
    }

    private var labelLine: some View {
        HStack(spacing: 12) {
            ForEach(labels.prefix(Self.mostLabels), id: \.name) { label in
                HStack(spacing: 4) {
                    Circle().fill(theme.label(label.color)).frame(width: 6, height: 6)
                    Text(verbatim: label.name).foregroundStyle(Color(hex: theme.text2))
                }
            }
            if labels.count > Self.mostLabels {
                Text("+\(labels.count - Self.mostLabels)").foregroundStyle(Color(hex: theme.text3))
            }
        }
        .font(.system(size: 12))
    }

    private var spoken: String {
        var words = ["Issue \(issue.number)", issue.title]
        if let takenBy { words.append(takenBy) }
        words += labels.map(\.name)
        if issue.comments > 0 { words.append("\(issue.comments) comments") }
        return words.joined(separator: ", ")
    }
}

private struct LabelChip: View {
    let title: String
    var color: Color?
    var count: Int?
    let isOn: Bool
    let theme: Theme
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Self.face(title: title, color: color, count: count, isOn: isOn, isHovered: isHovered, theme: theme)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }

    static func face(
        title: String, color: Color? = nil, count: Int? = nil, isOn: Bool = false, isHovered: Bool, theme: Theme
    ) -> some View {
        HStack(spacing: 5) {
            if let color { Circle().fill(color).frame(width: 6, height: 6) }
            Text(verbatim: title).font(.system(size: 12))
                .foregroundStyle(Color(hex: isOn ? theme.foreground : theme.text2))
            if let count { Text("\(count)").font(hint).foregroundStyle(Color(hex: theme.text3)) }
        }
        .lineLimit(1)
        .padding(.horizontal, 8).padding(.vertical, 2)
        .background(
            isOn
                ? Color(hex: theme.accent).opacity(0.12) : Color(hex: theme.surfaceHigh).opacity(isHovered ? 0.5 : 0),
            in: .rect(cornerRadius: 4)
        )
        .overlay {
            RoundedRectangle(cornerRadius: 4).strokeBorder(Color(hex: isOn ? theme.accent : theme.surfaceHigh))
        }
    }
}

/// Text to click, which lights up under the pointer.
struct PlainLink: View {
    let title: String
    let theme: Theme
    var color: String?
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Text(verbatim: title)
                .foregroundStyle(Color(hex: isHovered ? theme.foreground : color ?? theme.text3))
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .fixedSize()
        .onHover { isHovered = $0 }
    }
}

extension Theme {
    /// A label's colour from GitHub, nearer the text's where it would not be
    /// seen on the background.
    func label(_ hex: String) -> Color {
        let (r, g, b) = Self.visible(hex, on: background, towards: foreground) ?? Self.parts(text3)
        return Color(.sRGB, red: r, green: g, blue: b)
    }

    typealias Parts = (Double, Double, Double)

    /// `nil` for what is no colour.
    static func visible(_ hex: String, on background: String, towards text: String) -> Parts? {
        guard hex.count == 6, hex.allSatisfy(\.isHexDigit) else { return nil }
        let (color, text, behind) = (parts(hex), parts(text), luminance(parts(background)))
        for step in 0...10 {
            let share = Double(step) / 10
            let mixed = (
                color.0 + (text.0 - color.0) * share, color.1 + (text.1 - color.1) * share,
                color.2 + (text.2 - color.2) * share
            )
            let light = luminance(mixed)
            if (max(light, behind) + 0.05) / (min(light, behind) + 0.05) >= 3 { return mixed }
        }
        return text
    }

    private static func parts(_ hex: String) -> Parts {
        let value = UInt32(hex, radix: 16) ?? 0
        return (Double(value >> 16 & 0xFF) / 255, Double(value >> 8 & 0xFF) / 255, Double(value & 0xFF) / 255)
    }

    /// As WCAG has it.
    private static func luminance(_ color: Parts) -> Double {
        func linear(_ part: Double) -> Double { part <= 0.04045 ? part / 12.92 : pow((part + 0.055) / 1.055, 2.4) }
        return 0.2126 * linear(color.0) + 0.7152 * linear(color.1) + 0.0722 * linear(color.2)
    }
}
