import Observation
import SwiftUI

/// A key the reply box asks about before it types it.
enum ReplyKey: Equatable {
    case up, down, tab, enter, escape, delete, space
    /// Option+Up and Option+Down.
    case raise, lower
    /// Cmd+Up, or Ctrl+Up as on Linux, which is often Mission Control's.
    case leave
    case letter(Character)

    init?(_ event: NSEvent) {
        let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
        switch (event.specialKey, flags) {
        case (.upArrow, []): self = .up
        case (.downArrow, []): self = .down
        case (.upArrow, .option): self = .raise
        case (.downArrow, .option): self = .lower
        case (.upArrow, .command), (.upArrow, .control): self = .leave
        case (.tab, []): self = .tab
        case (.carriageReturn, []), (.enter, []): self = .enter
        case (.delete, []), (.deleteForward, []), (.backspace, []): self = .delete
        case (nil, []), (nil, .shift):
            guard let character = event.charactersIgnoringModifiers?.first else { return nil }
            self = character == "\u{1B}" ? .escape : character == " " ? .space : .letter(character)
        default: return nil
        }
    }
}

/// The list above the reply box: a session's commands after `/`, and other
/// sessions and files after `@`.
@Observable
final class CompletionModel {
    private(set) var typed: Typed?
    private(set) var matches: [Match] = []
    private(set) var chosen = 0
    private(set) var commands: [SlashCommand] = []
    /// The session the commands were borrowed from.
    private(set) var lender: String?
    private(set) var files = FileIndex()
    /// All that a reference can name.
    private(set) var sessions: [SessionRef] = []
    /// A reference the caret is in that names no session.
    private(set) var unresolved: String?
    private var dismissed: String?

    /// Changes the text box's text.
    @ObservationIgnored var onEdit: (TextEdit) -> Void = { _ in }
    @ObservationIgnored var titleOf: (String) -> String? = { _ in nil }
    @ObservationIgnored private let backend: any MentionBackend
    @ObservationIgnored private let project: Int
    @ObservationIgnored private var place: Place?
    @ObservationIgnored private var shown: String?
    @ObservationIgnored private var open: [Agent] = []
    @ObservationIgnored private var ended: [EndedSession] = []
    @ObservationIgnored private var text = ""
    @ObservationIgnored private var caret = 0
    /// Which question an answer is for.
    @ObservationIgnored private var asked = 0
    @ObservationIgnored private var askedEnded = 0

    init(backend: any MentionBackend, project: Int) {
        self.backend = backend
        self.project = project
    }

    var branches: Set<String> { Set(sessions.map(\.branch)) }

    /// Also on a bare `/`, to say that there are none yet.
    var isOpen: Bool {
        guard let typed, dismissed != typed.key else { return false }
        return !matches.isEmpty || typed == .command("")
    }

    var sessionCount: Int { matches.count(where: \.isSession) }

    // MARK: What it is for

    /// Another tab: `nil` when its agent takes no prompt.
    func show(_ place: Place?) {
        guard place != self.place else { return }
        self.place = place
        shown = if case .agent(let id) = place { id } else { nil }
        asked += 1
        commands = []
        lender = nil
        files = FileIndex()
        dismissed = nil
        typed = nil
        text = ""
        caret = 0
        listSessions()
        // A prompt put back can name a closed session before any @ is typed.
        loadEnded()
    }

    func update(_ agents: [Agent]) {
        let before = open.map(\.id)
        open = agents
        listSessions()
        if before != agents.map(\.id) { loadEnded() }
    }

    func loadEnded() {
        askedEnded += 1
        let asked = askedEnded
        Task {
            guard let ended = try? await backend.ended(in: project), asked == askedEnded else { return }
            self.ended = ended
            listSessions()
        }
    }

    private func listSessions() {
        let all = SessionRef.all(open: open, ended: ended, but: shown, now: .now)
        guard all != sessions else { return }
        sessions = all
        find()
    }

    // MARK: What is typed

    func type(_ text: String, caret: Int) {
        guard place != nil else { return }
        let before = typed
        self.text = text
        self.caret = caret
        typed = Typed.find(in: text, caret: caret)
        if typed?.key != before?.key {
            chosen = 0
            if typed == nil { dismissed = nil }
        }
        // Asked afresh whenever one is begun.
        if let typed, before == nil || before?.isMention != typed.isMention {
            if typed.isMention { loadFiles() } else { loadCommands() }
        }
        find()
    }

    private func find() {
        let matches: [Match] =
            switch typed {
            case .command(let name): Match.commands(commands, name)
            case .mention(_, let query): Match.mentions(query, sessions: sessions, files: files)
            case nil: []
            }
        if matches != self.matches { self.matches = matches }
        chosen = min(chosen, max(0, matches.count - 1))
        let at = isOpen ? nil : Reference.find(in: text).first {
            $0.range.location < caret && caret <= NSMaxRange($0.range)
        }
        let unknown = at.flatMap { at in sessions.contains { $0.branch == at.branch } ? nil : at.branch }
        if unknown != unresolved { unresolved = unknown }
    }

    private func loadCommands() {
        guard let place else { return }
        let asked = asked
        Task {
            guard let all = try? await backend.commands(at: place), asked == self.asked else { return }
            commands = all.commands
            lender = all.agent.flatMap { $0 == shown ? nil : titleOf($0) ?? "another session" }
            find()
        }
    }

    private func loadFiles() {
        guard let place else { return }
        let asked = asked
        Task {
            guard let all = try? await backend.files(at: place) else { return }
            let index = await Task.detached { FileIndex(all) }.value
            guard asked == self.asked else { return }
            files = index
            find()
        }
        loadEnded()
    }

    // MARK: Keys

    func press(_ key: ReplyKey, isRepeat: Bool) -> Bool {
        guard isOpen else { return false }
        switch key {
        case .escape:
            dismissed = typed?.key
            find()
        case .up where !matches.isEmpty: chosen = (chosen + matches.count - 1) % matches.count
        case .down where !matches.isEmpty: chosen = (chosen + 1) % matches.count
        case .tab where !matches.isEmpty, .enter where !matches.isEmpty:
            if !isRepeat { complete(chosen) }
        default: return false
        }
        return true
    }

    func complete(_ index: Int) {
        guard let typed, matches.indices.contains(index),
            let edit = matches[index].completing(typed, in: text)
        else { return }
        onEdit(edit)
    }
}

// MARK: Drawing

/// The list, over the end of the conversation.
struct CompletionList: View {
    let completion: CompletionModel
    let theme: Theme
    /// The click took the keyboard.
    let onPick: () -> Void

    private static let rowHeight: CGFloat = 32
    private static let most = 6
    private let mono = Font.system(size: 14, design: .monospaced)
    private let hint = Font.system(size: 12, design: .monospaced)

    private var isMention: Bool { completion.typed?.isMention ?? false }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if completion.matches.isEmpty {
                Text("No commands yet: a session lists them once it has started.")
                    .font(.system(size: 14)).foregroundStyle(Color(hex: theme.text3))
                    .padding(.horizontal, 12).padding(.vertical, 8)
            } else {
                rows
            }
            Color(hex: theme.surfaceHigh).frame(height: 1)
            Text(footer).font(hint).foregroundStyle(Color(hex: theme.text3)).lineLimit(1)
                .padding(.horizontal, 12).padding(.vertical, 4)
        }
        .padding(4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(hex: theme.surface), in: .rect(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Color(hex: theme.surfaceHigh)) }
        .padding(.horizontal, 16).padding(.bottom, 8)
    }

    private var rows: some View {
        let sessions = completion.sessionCount
        let all = completion.matches
        // Each kind under its name, when there are sessions.
        let heads = sessions == 0 ? 0 : sessions < all.count ? 2 : 1
        return ScrollViewReader { reader in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(all.indices, id: \.self) { index in
                        VStack(alignment: .leading, spacing: 0) {
                            if heads > 0, index == 0 || index == sessions {
                                Text(index == 0 ? "Sessions" : "Files")
                                    .font(.system(size: 11, weight: .semibold))
                                    .foregroundStyle(Color(hex: theme.text3))
                                    .frame(height: 20).padding(.horizontal, 12)
                            }
                            CompletionRow(
                                match: all[index], isChosen: index == completion.chosen, theme: theme,
                                mono: mono, hint: hint
                            )
                            .frame(height: Self.rowHeight)
                            .onTapGesture {
                                completion.complete(index)
                                onPick()
                            }
                        }
                        .id(index)
                    }
                }
            }
            .frame(height: CGFloat(min(all.count, Self.most)) * Self.rowHeight + CGFloat(heads) * 20)
            .onChange(of: completion.chosen) { reader.scrollTo(completion.chosen) }
            .onChange(of: all) { reader.scrollTo(completion.chosen) }
        }
    }

    private var footer: String {
        guard isMention else {
            guard !completion.commands.isEmpty else { return "Esc dismiss" }
            return "↑↓ choose · Tab complete · Esc dismiss · from "
                + (completion.lender.map { "\($0)'s" } ?? "this session's") + " command list"
        }
        let hasSessions = completion.sessionCount > 0
        let count = completion.files.paths.count
        return "↑↓ choose · Tab insert" + (hasSessions ? "" : " path") + " · Esc dismiss · "
            + (hasSessions ? "this project's sessions, " : "")
            + (completion.files.isTruncated
                ? "from the first \(count) files in the worktree" : "from the worktree's \(count) files")
    }
}

private struct CompletionRow: View {
    let match: Match
    let isChosen: Bool
    let theme: Theme
    let mono: Font
    let hint: Font
    @State private var isHovered = false

    var body: some View {
        HStack(spacing: 12) {
            switch match {
            case .file(let path):
                Text(verbatim: path).font(mono).foregroundStyle(Color(hex: theme.foreground))
                    .truncationMode(.head)
                Spacer(minLength: 0)
            case .command(let command):
                Text(verbatim: "/" + command.name + (command.hint.map { $0.isEmpty ? "" : " " + $0 } ?? ""))
                    .font(mono).foregroundStyle(Color(hex: theme.attention))
                    .frame(minWidth: 140, alignment: .leading).layoutPriority(1)
                Text(verbatim: command.description ?? "").font(.system(size: 14))
                    .foregroundStyle(Color(hex: theme.text2))
                Spacer(minLength: 0)
                Text(kind(command)).font(hint).foregroundStyle(Color(hex: theme.text3)).fixedSize()
            case .session(let session):
                dot(session)
                Text(verbatim: session.title).font(.system(size: 14))
                    .foregroundStyle(Color(hex: session.hasEnded ? theme.text3 : theme.foreground))
                    .layoutPriority(1)
                Text(verbatim: session.branch).font(mono).foregroundStyle(Color(hex: theme.text3))
                Spacer(minLength: 0)
                Text(session.status(now: .now)).font(hint).foregroundStyle(Color(hex: theme.text3))
                    .fixedSize()
            }
        }
        .lineLimit(1)
        .padding(.horizontal, 12)
        .frame(maxHeight: .infinity)
        .background(
            Color(hex: theme.surfaceHigh).opacity(isChosen ? 1 : isHovered ? 0.5 : 0),
            in: .rect(cornerRadius: 8)
        )
        .contentShape(.rect)
        .onHover { isHovered = $0 }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
    }

    private func kind(_ command: SlashCommand) -> String {
        ["builtin": "built-in", "skill": "skill", "plugin": "plugin"][command.kind ?? ""] ?? ""
    }

    /// As its tab's; hollow once it ended.
    @ViewBuilder private func dot(_ session: SessionRef) -> some View {
        let color =
            [
                "running": theme.accent, "needs_permission": theme.attention,
                "waiting_input": theme.attention, "done": theme.ok, "failed": theme.error,
            ][session.state] ?? theme.text3
        Group {
            if session.hasEnded {
                Circle().strokeBorder(Color(hex: color))
            } else {
                Circle().fill(Color(hex: color))
            }
        }
        .frame(width: 8, height: 8)
        .accessibilityHidden(true)
    }
}
