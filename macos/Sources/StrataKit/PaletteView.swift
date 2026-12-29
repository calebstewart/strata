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
            TextField(
                "", text: $model.query,
                prompt: Text("Search projects").foregroundStyle(Color(hex: theme.text3))
            )
            .textFieldStyle(.plain)
            .font(.system(size: 18))
            .foregroundStyle(Color(hex: theme.foreground))
            .focused($typing)
            .padding(.horizontal, 20)
            .frame(height: 56)

            if let message = model.message {
                Text(message)
                    .font(.system(size: 14))
                    .foregroundStyle(Color(hex: theme.text2))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20)
                    .padding(.bottom, 16)
            }
            if !model.rows.isEmpty {
                list
            }
        }
        .frame(width: Self.width)
        .background(Color(hex: theme.surface).opacity(0.78))
        .glassEffect(.regular, in: .rect(cornerRadius: 14))
        .clipShape(.rect(cornerRadius: 14))
        .frame(maxHeight: .infinity, alignment: .top)
        .onChange(of: model.isOpen, initial: true) { typing = model.isOpen }
    }

    private var list: some View {
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(model.rows) { row in
                        PaletteRow(row: row, selected: row.id == model.selected, theme: theme)
                            .frame(height: Self.rowHeight)
                            .contentShape(.rect)
                            .onTapGesture { Task { await model.choose(row.id) } }
                            .id(row.id)
                    }
                }
            }
            .scrollIndicators(.never)
            .frame(height: Self.rowHeight * CGFloat(min(model.rows.count, Self.visibleRows)))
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
    let theme: Theme

    var body: some View {
        HStack(spacing: 12) {
            Circle()
                .fill(theme.project(row.project.color))
                .frame(width: 8, height: 8)
            Text(name)
                .font(.system(size: 14))
                .foregroundStyle(Color(hex: theme.foreground))
                .layoutPriority(1)
            Text((row.project.path as NSString).abbreviatingWithTildeInPath)
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(Color(hex: theme.text3))
                .truncationMode(.middle)
            Spacer(minLength: 12)
            Text(row.hint)
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(Color(hex: theme.text2))
                .layoutPriority(1)
        }
        .lineLimit(1)
        .padding(.horizontal, 12)
        .frame(maxHeight: .infinity)
        .background(
            selected ? Color(hex: theme.surfaceHigh) : .clear, in: .rect(cornerRadius: 8)
        )
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }

    /// The name, with what matched in the accent. The daemon counts a name's
    /// characters as Unicode scalars.
    private var name: AttributedString {
        var name = AttributedString()
        for (at, scalar) in row.project.name.unicodeScalars.enumerated() {
            var part = AttributedString(String(scalar))
            if row.positions.contains(at) {
                part.foregroundColor = Color(hex: theme.accent)
            }
            name += part
        }
        return name
    }
}

extension PaletteModel.Row {
    /// Where the project is: in front, on another monitor, or closed.
    var hint: String {
        if project.active { return "here" }
        if let monitor = project.monitor { return "on \(monitor)" }
        if project.open { return "" }
        return project.windows > 0 ? "closed · \(project.windows) hidden" : "closed"
    }
}
