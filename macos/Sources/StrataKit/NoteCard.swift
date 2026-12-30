import AppKit
import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)

/// Puts a card under the place it is about, else over it, and at the top when
/// that is not in the page: always all in view, as far as there is room.
struct BesideLayout: Layout {
    static let margin: CGFloat = 12
    static let gap: CGFloat = 8

    var place: CGRect?
    var width: CGFloat = 360

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        guard let card = subviews.first else { return }
        let width = min(width, max(0, bounds.width - 2 * Self.margin))
        let height = card.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
        let at = Self.origin(of: CGSize(width: width, height: height), at: place, in: bounds.size)
        card.place(
            at: CGPoint(x: bounds.minX + at.x, y: bounds.minY + at.y),
            proposal: ProposedViewSize(width: width, height: height))
    }

    static func origin(of card: CGSize, at place: CGRect?, in room: CGSize) -> CGPoint {
        let right = max(margin, room.width - card.width - margin)
        let bottom = max(margin, room.height - card.height - margin)
        guard let place else { return CGPoint(x: min(max(margin, (room.width - card.width) / 2), right), y: margin) }
        let under = place.maxY + gap, over = place.minY - card.height - gap
        return CGPoint(
            x: min(max(margin, place.minX), right), y: min(max(margin, under <= bottom ? under : over), bottom))
    }
}

/// The card a note is written in, over the page.
struct NoteLayer: View {
    let notes: DesignNotes
    let theme: Theme

    var body: some View {
        if let card = notes.draft?.card {
            // Another note has a field of its own, with nothing to undo.
            BesideLayout(place: notes.place) { NoteCard(notes: notes, theme: theme).id(card) }
        }
    }
}

/// What a note is pinned to, and its text (shell/design/NoteCard.qml).
private struct NoteCard: View {
    private final class Field {
        weak var view: NSView?
        var isNew = true
    }

    @Bindable var notes: DesignNotes
    let theme: Theme
    @State private var height: CGFloat = 17
    @State private var isFocused = false
    @State private var field = Field()

    var body: some View {
        let number = notes.number(of: notes.draft?.id)
        VStack(alignment: .leading, spacing: 8) {
            Text(verbatim: (number.map { "\($0)  " } ?? "") + (notes.draft?.anchor.place ?? ""))
                .font(hint).foregroundStyle(Color(hex: theme.text3))
                .lineLimit(1).truncationMode(.tail)
            text(isSaved: number != nil)
            if let problem {
                Text(verbatim: problem).font(hint).foregroundStyle(Color(hex: theme.error))
                    .fixedSize(horizontal: false, vertical: true)
            }
            if notes.draft?.id == nil {
                Toggle(isOn: $notes.takesShots) {
                    Text(notes.takesShots && notes.shotPlace == nil ? "Attach crop · scroll it into view to crop" : "Attach crop")
                        .foregroundStyle(Color(hex: theme.text2))
                }
                .toggleStyle(.checkbox)
                .font(hint)
                .disabled(notes.isSaving)
                .help("Send a picture of what the note is pinned to")
            }
            HStack(spacing: 8) {
                if notes.draft?.id != nil {
                    CardButton(title: "Remove", theme: theme, action: notes.remove)
                }
                Spacer(minLength: 0)
                Text("Cmd+Enter").font(hint).foregroundStyle(Color(hex: theme.text3)).lineLimit(1)
                CardButton(title: "Cancel", theme: theme, action: notes.cancel)
                CardButton(
                    title: notes.draft?.id == nil ? "Save note" : "Save", isPrimary: true, theme: theme,
                    action: notes.save
                )
                .disabled(!notes.canSave)
            }
            .fixedSize(horizontal: false, vertical: true)
            .disabled(notes.isSaving)
        }
        .padding(12)
        .background {
            // Its clicks are not the page's.
            RoundedRectangle(cornerRadius: 12).fill(Color(hex: theme.surface))
                .onTapGesture(perform: focus)
        }
        .overlay {
            RoundedRectangle(cornerRadius: 12).strokeBorder(Color(hex: theme.attention)).allowsHitTesting(false)
        }
        .shadow(color: .black.opacity(0.3), radius: 8, y: 2)
        .onAppear { notes.onFocus = focus }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(notes.draft?.id == nil ? "New note" : "Note \(number ?? 0)")
    }

    private var problem: String? {
        if let error = notes.error { return error }
        return notes.length > DesignNotes.most
            ? "Too long: \(notes.length) of \(DesignNotes.most) characters." : nil
    }

    private func text(isSaved: Bool) -> some View {
        CardField(
            label: "Note", text: $notes.text, height: $height, isReadOnly: notes.isSaving,
            style: RowStyle(theme), onKey: press, onFocusChange: { isFocused = $0 },
            onReady: { view in
                field.view = view
                // Once it is in the window.
                Task {
                    for _ in 0..<50 where field.isNew {
                        focus()
                        if field.isNew { try? await Task.sleep(for: .milliseconds(10)) }
                    }
                }
            }
        )
        .overlay(alignment: .topLeading) {
            if notes.text.isEmpty {
                Text(isSaved ? "The note" : "What should change here?")
                    .font(.system(size: 14)).foregroundStyle(Color(hex: theme.text3))
                    .allowsHitTesting(false).accessibilityHidden(true)
            }
        }
        .frame(height: min(max(height, 34), 144))
        .padding(8)
        .background(Color(hex: theme.background), in: .rect(cornerRadius: 8))
        .overlay {
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(Color(hex: isFocused ? theme.accent : theme.surfaceHigh))
        }
    }

    /// The end of what is there is where the user goes on.
    private func focus() {
        guard let view = field.view as? NSTextView, let window = view.window else { return }
        if window.firstResponder !== view { window.makeFirstResponder(view) }
        if field.isNew {
            view.setSelectedRange(NSRange(location: (view.string as NSString).length, length: 0))
            field.isNew = false
        }
    }

    private func press(_ key: CardField.Key) {
        switch key {
        case .submit: notes.save()
        case .escape: notes.cancel()
        case .submitInBackground, .next, .previous: break
        }
    }
}

/// How many notes there are, those with no place in the page, and how to
/// make one.
struct DesignFooter: View {
    let model: DesignModel
    let theme: Theme

    private var notes: DesignNotes { model.notes }

    var body: some View {
        let problem = model.status ?? notes.status
        HStack(spacing: 12) {
            Text(verbatim: problem ?? notes.summary)
                .foregroundStyle(Color(hex: problem == nil ? theme.text3 : theme.error)).truncationMode(.tail)
                .help(problem ?? "")
                .layoutPriority(0.5)
            if !notes.unplaced.isEmpty { unplaced.layoutPriority(1) }
            Spacer(minLength: 0)
            ViewThatFits(in: .horizontal) {
                hints(notes.isExploring ? "Explore: clicks go to the page" : "click: element · drag: text", isLong: true)
                hints(notes.isExploring ? "Explore: clicks go to the page" : "click: element · drag: text", isLong: false)
                Color.clear.frame(width: 0, height: 0)
            }
        }
        .font(hint)
        .lineLimit(1)
        .padding(.horizontal, 16)
        .frame(height: 32)
        .background(Color(hex: theme.surface))
        .overlay(alignment: .top) { Color(hex: theme.surfaceHigh).frame(height: 1) }
    }

    private func hints(_ clicks: String, isLong: Bool) -> some View {
        Text(clicks + (isLong ? "  ·  sent from the agent window" : ""))
            .foregroundStyle(Color(hex: theme.text3)).fixedSize()
    }

    /// Listed, never dropped. Each opens its card.
    private var unplaced: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 4) {
                Text("unplaced:").foregroundStyle(Color(hex: theme.warn))
                ForEach(notes.unplaced) { note in
                    let number = notes.number(of: note.id) ?? 0
                    Button { notes.open(note: note.id) } label: {
                        Text(verbatim: "\(number)").foregroundStyle(Color(hex: theme.warn))
                            .padding(.horizontal, 5)
                            .overlay { RoundedRectangle(cornerRadius: 4).strokeBorder(Color(hex: theme.warn)) }
                            .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .disabled(note.isAnswer)
                    .help(note.isAnswer ? "\(note.label ?? "") · its question is not in the page now" : "\(note.anchor.place)\n\(note.note ?? "")")
                    .accessibilityLabel("Note \(number), not in the page now")
                }
            }
        }
        .scrollIndicators(.never)
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .fixedSize(horizontal: notes.unplaced.count <= 8, vertical: false)
    }
}

/// Annotate, where clicks pin notes, or Explore, where they are the page's.
struct ModePicker: View {
    @Bindable var notes: DesignNotes
    /// One button, for the first of them.
    var isNarrow = false

    var body: some View {
        Group {
            if isNarrow {
                Toggle("Annotate", isOn: Binding { !notes.isExploring } set: { notes.isExploring = !$0 })
                    .toggleStyle(.button)
            } else {
                Picker("Clicks", selection: $notes.isExploring) {
                    Text("Annotate").tag(false)
                    Text("Explore").tag(true)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }
        }
        .fixedSize()
        .help("Annotate: a click or a selection pins a note. Explore: clicks go to the page.")
    }
}
