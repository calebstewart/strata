import SwiftUI

public struct PaletteView: View {
    /// nix/theme.nix's `size.palette`, and room for the shadow around it.
    public static let width: CGFloat = 760
    static let rowHeight: CGFloat = 40
    static let visibleRows = 10

    @Bindable var model: PaletteModel
    let theme: Theme
    @FocusState private var typing: Bool

    public init(model: PaletteModel, theme: Theme) {
        self.model = model
        self.theme = theme
    }

    public var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                if model.mode == .conversations { ScopeChip(scope: model.scope, theme: theme) }
                TextField(
                    "", text: $model.query,
                    prompt: Text(prompt).foregroundStyle(Color(hex: theme.text3))
                )
                .textFieldStyle(.plain)
                .font(.system(size: 18))
                .foregroundStyle(Color(hex: theme.foreground))
                .focused($typing)
            }
            .padding(.horizontal, 20)
            .frame(height: 56)

            if let message = model.message {
                Text(message)
                    .font(.system(size: 14))
                    .foregroundStyle(Color(hex: theme.text2))
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20)
                    .padding(.bottom, 16)
            }
            if !model.rows.isEmpty {
                list
            }
            if let clip = model.preview {
                ClipPreview(clip: clip, theme: theme).id(clip.id)
            }
            if model.mode == .conversations {
                HitPreview(hit: model.hit, keys: model.keys, theme: theme)
            }
            if model.mode == .designs { PaletteKeys(text: model.keys, theme: theme) }
            if let agent = model.newAgent {
                NewAgentInfo(agent: agent, theme: theme)
            }
        }
        .frame(width: Self.width)
        .background(Color(hex: theme.surface).opacity(0.78))
        .glassEffect(.regular, in: .rect(cornerRadius: 14))
        .clipShape(.rect(cornerRadius: 14))
        .frame(maxHeight: .infinity, alignment: .top)
        .onChange(of: model.isOpen, initial: true) { typing = model.isOpen }
    }

    private var prompt: String {
        switch model.mode {
        case .search: "Search projects, windows, apps and actions"
        case .clipboard: "Search the clipboard's history"
        case .designs: "Search designs…"
        case .conversations:
            "Search what was said in \(model.scope.isAll ? "any session" : model.scope.name)…"
        case .newAgent: model.newAgent?.field == .name ? "The branch's name" : "What should it do?"
        }
    }

    /// Fewer over a preview.
    private var visibleRows: Int { model.mode == .search ? Self.visibleRows : 8 }

    private var list: some View {
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(model.rows) { row in
                        PaletteRow(
                            row: row, selected: row.id == model.selected,
                            confirming: row.id == model.confirming, theme: theme
                        )
                            .frame(height: Self.rowHeight)
                            .contentShape(.rect)
                            .onTapGesture {
                                // A double click's second is no confirmation.
                                // Only a mouse event has a count: asking
                                // another, as under VoiceOver, is a crash.
                                if let event = NSApp.currentEvent,
                                    [.leftMouseDown, .leftMouseUp].contains(event.type),
                                    event.clickCount > 1
                                {
                                    return
                                }
                                Task { await model.choose(row.id) }
                            }
                            .id(row.id)
                    }
                }
            }
            .scrollIndicators(.never)
            .frame(height: Self.rowHeight * CGFloat(min(model.rows.count, visibleRows)))
            .padding(.horizontal, 8)
            .padding(.bottom, 8)
            .onChange(of: model.selected) { _, id in
                if let id { scroll.scrollTo(id) }
            }
        }
    }
}

struct PaletteRow: View {
    let row: PaletteModel.Row
    let selected: Bool
    let confirming: Bool
    let theme: Theme

    var body: some View {
        HStack(spacing: 12) {
            mark.frame(width: 20, height: 20)
            Text(label)
                .font(.system(size: 14))
                .truncationMode(.tail)
                .foregroundStyle(Color(hex: confirming ? theme.background : theme.foreground))
                .layoutPriority(1)
            Text(detail)
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(Color(hex: theme.text3))
                .truncationMode(.middle)
            Spacer(minLength: 12)
            Text(confirming ? "Enter again to confirm" : row.entry.hint)
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(Color(hex: confirming ? theme.background : theme.text2))
                .layoutPriority(1)
        }
        .lineLimit(1)
        .padding(.horizontal, 12)
        .frame(maxHeight: .infinity)
        .background(fill, in: .rect(cornerRadius: 8))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }

    private var fill: Color {
        if confirming { return Color(hex: theme.error) }
        return selected ? Color(hex: theme.surfaceHigh) : .clear
    }

    /// A project's colour, or the app's icon.
    @ViewBuilder private var mark: some View {
        switch row.entry.target {
        case .project(let project):
            Circle().fill(theme.project(project.color)).frame(width: 8, height: 8)
        case .window(let window): icon(window.app)
        case .app(let app): icon(app.key)
        case .action(let action):
            Image(systemName: action.symbol)
                .foregroundStyle(Color(hex: confirming ? theme.background : theme.text2))
        case .clipboard, .clearClipboard: symbol("clipboard")
        case .clip(let clip):
            switch clip.content {
            case .text: symbol("text.alignleft")
            case .image: symbol("photo")
            case .files: symbol("doc")
            }
        case .timer(let timer): symbol(timer.isAlarm ? "alarm" : "timer")
        case .cancelTimer(let timer): symbol(timer.isAlarm ? "alarm" : "timer")
        case .awake(let which): symbol(which == .off ? "moon.zzz" : "cup.and.saucer")
        case .session(let session): dot(theme.color(session.tone))
        case .newAgent: symbol("plus")
        case .intake: idea
        case .reopen: symbol("arrow.counterclockwise")
        case .conversations: symbol("text.magnifyingglass")
        case .designs, .design: symbol("rectangle.lefthalf.inset.filled")
        case .hit(let hit, let tone):
            if hit.idea != nil {
                idea
            } else {
                dot(
                    tone.map(theme.color)
                        ?? Color(hex: theme.text3).opacity(hit.state == "closed" ? 1 : 0.4))
            }
        case .path:
            Image(systemName: "plus").foregroundStyle(Color(hex: theme.text2))
        }
    }

    private var idea: some View {
        Text(verbatim: "◆").font(.system(size: 12)).foregroundStyle(Color(hex: theme.text2))
    }

    private func dot(_ color: Color) -> some View {
        Circle().fill(color).frame(width: 8, height: 8)
    }

    private func symbol(_ name: String) -> some View {
        Image(systemName: name).foregroundStyle(Color(hex: theme.text2))
    }

    @ViewBuilder private func icon(_ app: String) -> some View {
        if let icon = Icons.shared.of(app) {
            Image(decorative: icon, scale: 2)
        } else {
            Color.clear.onAppear { Icons.shared.find(app) }
        }
    }

    private var detail: String {
        switch row.entry.target {
        case .project(let project): (project.path as NSString).abbreviatingWithTildeInPath
        default: ""
        }
    }

    /// The label, with what matched in the accent. The daemon counts a
    /// label's characters as Unicode scalars.
    private var label: AttributedString {
        var label = AttributedString()
        for (at, scalar) in row.entry.label.unicodeScalars.enumerated() {
            var part = AttributedString(String(scalar))
            if !confirming, row.positions.contains(at) {
                part.foregroundColor = Color(hex: theme.accent)
            }
            label += part
        }
        return label
    }
}
