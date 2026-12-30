import SwiftUI

/// Under the conversations found: three lines of what was said in the
/// selected one, and the keys.
struct HitPreview: View {
    static let height: CGFloat = 98

    let hit: Hit?
    let keys: String
    let theme: Theme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let hit {
                Text(excerpt(of: hit))
                    .font(.system(size: 12))
                    .foregroundStyle(Color(hex: theme.text2))
                    .lineLimit(3)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background(Color(hex: theme.surface), in: .rect(cornerRadius: 8))
                    .padding(.horizontal, 8)
            }
            PaletteKeys(text: keys, theme: theme)
        }
        .frame(height: hit == nil ? nil : Self.height)
    }

    private func excerpt(of hit: Hit) -> AttributedString {
        hit.pieces.reduce(into: AttributedString()) { all, piece in
            var part = AttributedString(piece.text)
            if piece.isMarked {
                part.foregroundColor = Color(hex: theme.accent)
                part.inlinePresentationIntent = .stronglyEmphasized
            }
            all += part
        }
    }
}

struct PaletteKeys: View {
    let text: String
    let theme: Theme

    var body: some View {
        Text(verbatim: text)
            .font(.system(size: 11, design: .monospaced))
            .foregroundStyle(Color(hex: theme.text3))
            .lineLimit(1)
            .padding(.horizontal, 20)
            .frame(maxWidth: .infinity, minHeight: 32, maxHeight: 32, alignment: .leading)
    }
}

/// Under a new agent's prompt: where it starts, and its branch.
struct NewAgentInfo: View {
    let agent: NewAgent
    let theme: Theme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: "New agent in \(agent.project.name)" + (agent.isStarting ? " - starting…" : ""))
                .font(.system(size: 14))
                .foregroundStyle(Color(hex: theme.text2))
                .lineLimit(1)
                .padding(.horizontal, 20)
                .frame(height: 32)
            PaletteKeys(
                text: agent.field == .name
                    ? "Editing the branch name  -  Tab prompt  -  Enter start  -  Esc back"
                    : "Branch \(agent.branch)  -  Tab edit name  -  Enter start  -  Esc back",
                theme: theme)
        }
        .padding(.bottom, 8)
    }
}

/// Where conversations are searched.
struct ScopeChip: View {
    let scope: SearchScope
    let theme: Theme

    var body: some View {
        Text(verbatim: "Conversations · \(scope.label)")
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(Color(hex: theme.background))
            .lineLimit(1)
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(Color(hex: theme.accent), in: .rect(cornerRadius: 4))
            .frame(maxWidth: 320, alignment: .leading)
            .fixedSize()
    }
}

extension Theme {
    func color(_ tone: Session.Tone) -> Color {
        switch tone {
        case .attention: Color(hex: attention)
        case .accent: Color(hex: accent)
        case .ok: Color(hex: ok)
        case .error: Color(hex: error)
        case .quiet: Color(hex: muted)
        }
    }
}
