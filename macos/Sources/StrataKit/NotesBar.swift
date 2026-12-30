import AppKit
import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)

/// Notes that wait to be sent and are about one thing: a design, or the lines
/// of a diff.
struct NoteGroup: Identifiable {
    struct Row: Identifiable {
        /// The daemon's, by which it is removed.
        var id: Int
        /// What it is pinned to: a name, and its text.
        var lead: String
        var quoted: String
        var note: String
    }

    /// `design` or `review`.
    var id: String
    var title: String
    /// Oldest first: their numbers are their places.
    var rows: [Row]
    /// What the reply box sends next takes them.
    var goes = true
    var onRemove: (Int) -> Void
    var onClear: () -> Void
}

extension NoteGroup.Row {
    init(_ note: Design.Note) {
        id = note.id
        switch note.kind {
        case "answer":
            let label = note.label ?? ""
            (lead, quoted) = ("?", label.isEmpty ? note.question ?? "" : label)
            self.note = (note.values ?? []).joined(separator: ", ")
        case "text":
            (lead, quoted) = ("", "“\(note.quote ?? "")”")
            self.note = note.note ?? ""
        default:
            let text = note.excerpt ?? ""
            (lead, quoted) = (note.selector ?? note.tag ?? "", text.isEmpty ? "" : "“\(text)”")
            self.note = note.note ?? ""
        }
    }

    /// Its first line.
    var line: String {
        let lines = note.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
        return (lines.first.map(String.init) ?? "") + (lines.count > 1 ? " …" : "")
    }
}

extension AgentModel {
    /// The notes that go with what is sent next.
    var noteGroups: [NoteGroup] {
        guard let agent, agent.isHosted, let id = agent.id else { return [] }
        let tab = selected
        var groups: [NoteGroup] = []
        if let design = designs.all[id], !design.notes.isEmpty {
            let count = design.notes.count
            groups.append(
                NoteGroup(
                    id: "design",
                    title: "◧ \(count == 1 ? "1 note" : "\(count) notes") on "
                        + (design.path as NSString).lastPathComponent,
                    rows: design.notes.map(NoteGroup.Row.init),
                    onRemove: { [weak self] note in
                        self?.attempt(on: tab) { try await $0.remove(note: note, of: id) }
                    },
                    onClear: { [weak self] in
                        self?.attempt(on: tab) { try await $0.clearNotes(of: id) }
                    }))
        }
        if let review = reviewGroup(of: agent, id) { groups.append(review) }
        return groups
    }

    /// `noteGroups`' notes that go.
    var noteCount: Int { noteGroups.reduce(0) { $0 + ($1.goes ? $1.rows.count : 0) } }

    /// ` with 2 notes`, or nothing.
    static func with(notes count: Int) -> String {
        count == 0 ? "" : " with \(count) \(count == 1 ? "note" : "notes")"
    }

    /// Enter sends the notes from an empty box. They do not answer a question.
    var sendsNotesAlone: Bool { noteCount > 0 && asked?.kind != .question }

    func clearNotes() {
        for group in noteGroups { group.onClear() }
    }

    /// A note on the design is being written, and does not go.
    var isWritingNote: Bool { agent?.id.map { designs.writing.contains($0) } ?? false }

    /// What was being written on designs of this session that are gone.
    var keptNotes: [KeptNote] {
        guard let id = agent?.id else { return [] }
        return designs.kept.values.filter { $0.agent == id }.sorted { $0.design < $1.design }
    }

    /// Puts it in the reply box, after what is there.
    func take(_ note: KeptNote) {
        guard !isReadOnly, designs.takeKept(of: note.design) != nil else { return }
        let words = "On \(note.draft.anchor.place) in \(note.path): \(note.draft.said)"
        draft = draft.isEmpty ? words : draft + "\n\n" + words
        onFocus()
    }

    func drop(_ note: KeptNote) {
        _ = designs.takeKept(of: note.design)
        onFocus()
    }
}

/// The notes above the reply box, which it joins
/// (shell/agents/NotesBar.qml).
struct NotesBar: View {
    let groups: [NoteGroup]
    /// One that is still being written.
    var isWriting = false
    /// The same, on lines of the diff.
    var isWritingReview = false
    var kept: [KeptNote] = []
    /// Ctrl+Backspace clears them now.
    var clearsByKey = false
    var isLocked = false
    let theme: Theme
    var onTake: (KeptNote) -> Void = { _ in }
    var onDrop: (KeptNote) -> Void = { _ in }
    var onShowReview: () -> Void = {}

    var isEmpty: Bool { groups.isEmpty && !isWriting && !isWritingReview && kept.isEmpty }

    private static let most = 4
    private static let line: CGFloat = 24

    var body: some View {
        let shape = UnevenRoundedRectangle(topLeadingRadius: 8, topTrailingRadius: 8)
        VStack(alignment: .leading, spacing: 8) {
            ForEach(groups) { group in
                VStack(alignment: .leading, spacing: 4) {
                    head(group)
                    ScrollView {
                        VStack(spacing: 0) {
                            ForEach(Array(group.rows.enumerated()), id: \.element.id) { index, row in
                                NoteLine(
                                    number: index + 1, row: row, isLocked: isLocked, theme: theme
                                ) { group.onRemove(row.id) }
                                .frame(height: Self.line)
                            }
                        }
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    // Half a row says that there are more.
                    .frame(
                        height: group.rows.count > Self.most
                            ? (CGFloat(Self.most) + 0.5) * Self.line : CGFloat(group.rows.count) * Self.line)
                }
            }
            if isWriting {
                Text("◧ 1 note being written in the design window: save it there, or it does not go")
                    .foregroundStyle(Color(hex: theme.warn))
            }
            if isWritingReview {
                HStack(spacing: 8) {
                    Text("◧ 1 note being written in Changes: save it there, or it does not go")
                        .foregroundStyle(Color(hex: theme.warn))
                    Spacer(minLength: 0)
                    link("show", action: onShowReview)
                }
            }
            ForEach(kept, id: \.design) { note in
                HStack(spacing: 8) {
                    Text(
                        verbatim: "◧ not saved, on \((note.path as NSString).lastPathComponent), now closed: "
                            + note.draft.said.replacing("\n", with: " ")
                    )
                    .foregroundStyle(Color(hex: theme.warn)).help(note.draft.said)
                    Spacer(minLength: 0)
                    link("put in reply") { onTake(note) }
                    link("×") { onDrop(note) }.accessibilityLabel("Drop the note")
                }
            }
        }
        .font(hint)
        .lineLimit(1)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(hex: theme.attention).opacity(0.06), in: shape)
        .overlay { shape.strokeBorder(Color(hex: theme.attention).opacity(0.45)) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Notes to send")
    }

    private func head(_ group: NoteGroup) -> some View {
        HStack(spacing: 12) {
            Text(verbatim: group.title).foregroundStyle(Color(hex: theme.attention)).truncationMode(.tail)
            Spacer(minLength: 0)
            let isFirst = clearsByKey && group.id == groups.first?.id
            link(
                groups.count > 1
                    ? "clear" + (isFirst ? " · Ctrl+Backspace all" : "")
                    : "clear all" + (isFirst ? " · Ctrl+Backspace" : ""),
                action: group.onClear)
        }
    }

    private func link(_ title: String, action: @escaping () -> Void) -> some View {
        NoteLink(title: title, theme: theme, action: action).disabled(isLocked)
    }
}

private struct NoteLink: View {
    let title: String
    let theme: Theme
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button {
            // The second click of two is not for the row that moved up.
            if let event = NSApp.currentEvent, event.type == .leftMouseUp, event.clickCount > 1 { return }
            action()
        } label: {
            Text(title).foregroundStyle(Color(hex: isHovered ? theme.foreground : theme.text3))
                .padding(.horizontal, 4).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .fixedSize()
        .onHover { isHovered = $0 }
    }
}

private struct NoteLine: View {
    let number: Int
    let row: NoteGroup.Row
    let isLocked: Bool
    let theme: Theme
    let onRemove: () -> Void
    @State private var width: CGFloat = 0

    var body: some View {
        HStack(spacing: 8) {
            Text("\(number)").fontWeight(.semibold).foregroundStyle(Color(hex: theme.background))
                .font(.system(size: 11, design: .monospaced))
                .frame(minWidth: 16, minHeight: 16)
                .background(Color(hex: theme.attention), in: .capsule)
            if !row.lead.isEmpty { part(row.lead, theme.foreground, 0.3) }
            if !row.quoted.isEmpty { part(row.quoted, theme.text2, 0.35) }
            Text(verbatim: row.line).foregroundStyle(Color(hex: theme.foreground)).truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
            NoteLink(title: "×", theme: theme, action: onRemove).disabled(isLocked)
                .accessibilityLabel("Remove note \(number)")
        }
        .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
        .help([row.lead, row.quoted, row.note].filter { !$0.isEmpty }.joined(separator: "\n"))
    }

    /// As wide as it is, up to a share of the row.
    private func part(_ text: String, _ color: String, _ share: CGFloat) -> some View {
        Text(verbatim: text.replacing("\n", with: " ")).foregroundStyle(Color(hex: color)).truncationMode(.tail)
            .frame(maxWidth: width * share, alignment: .leading)
            .fixedSize(horizontal: true, vertical: false)
    }
}
