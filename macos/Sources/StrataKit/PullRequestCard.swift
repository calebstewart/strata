import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)
private let label = Font.system(size: 13, weight: .medium)

/// What a second `o` sends: where it goes, its title and its text, which
/// scrolls. An agent wrote it, so it is plain text, and a character that
/// draws as nothing shows its number.
struct PullRequestCard: View {
    let ask: PullRequestAsk
    /// What it says while the text is written.
    var question: String?
    /// The notes that the agent did not get.
    var unsent = UnsentNotes()
    let theme: Theme

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let shown = ask.shown {
                if let note = shown.note { line(note, label, theme.error) }
                line(shown.draft.question, label.weight(.semibold), theme.warn)
                if let warning = shown.draft.warning { line(warning, label, theme.error) }
                if let title = shown.draft.title {
                    line(title, label, theme.foreground)
                    if let body = shown.draft.body, !body.isEmpty {
                        PullRequestText(text: PlainLine.shown(body), ask: ask, theme: theme)
                            .id(shown.draft.draft)
                    } else {
                        line("It has no text.", hint, theme.text3)
                    }
                }
                line(shown.draft.hint(unsent: unsent.hints), hint, theme.text3)
            } else {
                if let question { line(question, label.weight(.semibold), theme.warn) }
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    line("Writing the pull request…", label, theme.text3)
                }
                line((unsent.hints + ["Esc to cancel"]).joined(separator: " · "), hint, theme.text3)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(hex: theme.warn).opacity(0.06), in: .rect(cornerRadius: 8))
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Color(hex: theme.warn)) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Pull request")
    }

    private func line(_ text: String, _ font: Font, _ color: String) -> some View {
        Text(verbatim: PlainLine.shown(text)).font(font).foregroundStyle(Color(hex: color))
            .fixedSize(horizontal: false, vertical: true)
    }
}

private struct PullRequestText: View {
    /// How far it is scrolled, and what there is.
    private struct Extent: Equatable {
        var top: CGFloat = 0
        var height: CGFloat = 0
        var whole: CGFloat = 0

        var isLong: Bool { whole > height + 1 }
        var isAtEnd: Bool { top + height >= whole - 1 }
    }

    let text: String
    let ask: PullRequestAsk
    let theme: Theme
    @State private var position = ScrollPosition(edge: .top)
    @State private var extent = Extent()

    var body: some View {
        ScrollView {
            Text(verbatim: text).font(hint).foregroundStyle(Color(hex: theme.text2))
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollPosition($position)
        .scrollBounceBehavior(.basedOnSize)
        .frame(maxHeight: 128)
        .fixedSize(horizontal: false, vertical: true)
        .onScrollGeometryChange(for: Extent.self) {
            Extent(top: $0.contentOffset.y, height: $0.containerSize.height, whole: $0.contentSize.height)
        } action: {
            extent = $1
            ask.isLong = $1.isLong
        }
        .onChange(of: ask.pages) {
            // From the end it starts over.
            let page = max(extent.height - 16, 16) * CGFloat(ask.step)
            let next = ask.step > 0 && extent.isAtEnd ? 0 : extent.top + page
            position.scrollTo(y: min(max(next, 0), extent.whole - extent.height))
        }
        if extent.isLong {
            Text(extent.isAtEnd ? "The end of its text." : "There is more text, and all of it is sent: Space shows the rest.")
                .font(hint).foregroundStyle(Color(hex: theme.warn))
        }
    }
}
