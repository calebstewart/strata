import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)
private let eyebrow = Font.system(size: 11, weight: .semibold, design: .monospaced)

/// What the view draws, and whether it is down.
@Observable
final class OverlayModel {
    var content = OverlayContent()
    var layout = OverlayLayout(size: .zero)
    var isDown = false
}

/// A shade that comes down from the status line (shell/overlay's
/// OverlayWindow.qml), over the work, which stays in view below it.
struct OverlayView: View {
    let model: OverlayModel
    let theme: Theme
    let open: (_ project: Int) -> Void
    let choose: (OverlayContent.Chip) -> Void
    let toggleAwake: () -> Void

    private var content: OverlayContent { model.content }
    private var layout: OverlayLayout { model.layout }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TabRow(
                tabs: content.tabs, width: layout.size.width, notch: layout.notch, theme: theme,
                open: open)
            VStack(alignment: .leading, spacing: 16) {
                header
                agents
            }
            .padding(OverlayLayout.space)
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .background(Color(hex: theme.surface).opacity(0.82))
        .glassEffect(.regular, in: shape)
        .clipShape(shape)
        .overlay {
            // Half of it is outside the shape.
            OverlayEdge().stroke(Color(hex: theme.text3).opacity(0.55), lineWidth: 2)
                .clipShape(shape).allowsHitTesting(false)
        }
        .contentShape(shape)
        // All of it, whatever its height, and as far as its shadow, which
        // would show through the glass if one were ahead.
        .visualEffect { [isDown = model.isDown] view, space in
            view.offset(y: isDown ? 0 : -space.size.height - OverlayShadow.room)
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .clipped()
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Overlay")
    }

    private var shape: UnevenRoundedRectangle { OverlayEdge.shade }

    // MARK: the clock and the tiles

    private var header: some View {
        HStack(alignment: .top, spacing: 32) {
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: content.clock)
                    .font(.system(size: 64, weight: .ultraLight)).tracking(-2.5).monospacedDigit()
                    .foregroundStyle(Color(hex: theme.foreground))
                    .frame(height: 74)
                Text(verbatim: content.date).font(.system(size: 18))
                    .foregroundStyle(Color(hex: theme.text2))
                    .frame(height: 24)
            }
            .fixedSize()
            HStack(spacing: 12) {
                ForEach(content.tiles) { tile in
                    if tile.kind == .awake {
                        Button(action: toggleAwake) { OverlayTile(tile: tile, theme: theme) }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(.isToggle)
                    } else {
                        OverlayTile(tile: tile, theme: theme)
                    }
                }
            }
        }
        .frame(height: OverlayLayout.header, alignment: .top)
    }

    // MARK: the agents

    private var agents: some View {
        let shown = layout.shown(of: content.chips.count)
        return VStack(alignment: .leading, spacing: 0) {
            Text("AGENTS").font(eyebrow).tracking(1.3).foregroundStyle(Color(hex: theme.text3))
                .padding(.top, 6)
                .frame(height: OverlayLayout.boxHeading)
                .accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: 0) {
                ForEach(content.chips.prefix(shown)) { chip in
                    Button { choose(chip) } label: { row(chip) }
                        .buttonStyle(.plain)
                        .disabled(chip.project == nil)
                }
                if shown < content.chips.count {
                    note("+\(content.chips.count - shown) more")
                }
                if content.chips.isEmpty {
                    note(content.isConnected ? "No agents" : "strata is not running")
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.bottom, OverlayLayout.boxEnd)
        }
        .padding(.horizontal, 12)
        .background(Color(hex: theme.surfaceHigh).opacity(0.45), in: .rect(cornerRadius: 12))
    }

    private func note(_ text: String) -> some View {
        Text(verbatim: text).font(.system(size: 13)).foregroundStyle(Color(hex: theme.text3))
            .lineLimit(1)
            .frame(height: OverlayLayout.row)
    }

    private func row(_ chip: OverlayContent.Chip) -> some View {
        let tone = color(chip.tone)
        return HStack(spacing: 8) {
            Circle().fill(tone).frame(width: 8, height: 8)
            Text(verbatim: chip.title).font(hint).foregroundStyle(Color(hex: theme.foreground))
                .layoutPriority(1)
            if !chip.detail.isEmpty {
                Text(verbatim: "· " + chip.detail).font(hint)
                    .foregroundStyle(Color(hex: theme.text3))
            }
            Spacer(minLength: 8)
            Text(verbatim: chip.state).font(hint).foregroundStyle(tone).fixedSize()
        }
        .lineLimit(1)
        .frame(maxWidth: OverlayLayout.line)
        .frame(height: OverlayLayout.row)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }

    private func color(_ tone: AgentStatus.Tone) -> Color {
        switch tone {
        case .accent: Color(hex: theme.accent)
        case .attention: Color(hex: theme.attention)
        case .ok: Color(hex: theme.ok)
        case .warn: Color(hex: theme.warn)
        case .error: Color(hex: theme.error)
        case .quiet: Color(hex: theme.text3)
        }
    }
}

/// The shade's lower edge and corners. The others are the monitor's.
nonisolated struct OverlayEdge: Shape {
    static let radius = 16.0
    static let shade = UnevenRoundedRectangle.rect(
        bottomLeadingRadius: radius, bottomTrailingRadius: radius)

    func path(in rect: CGRect) -> Path {
        let r = Self.radius
        return Path { path in
            path.move(to: .init(x: rect.minX, y: rect.maxY - r))
            path.addArc(
                tangent1End: .init(x: rect.minX, y: rect.maxY),
                tangent2End: .init(x: rect.minX + r, y: rect.maxY), radius: r)
            path.addArc(
                tangent1End: .init(x: rect.maxX, y: rect.maxY),
                tangent2End: .init(x: rect.maxX, y: rect.maxY - r), radius: r)
        }
    }
}

/// The shade's shadow (nix/theme.nix's `glass.shadow`), without what would be
/// under the shade and darken its glass.
struct OverlayShadow: View {
    nonisolated static let blur = 40.0
    nonisolated static let drop = 16.0
    /// How far it reaches below the shade.
    nonisolated static let room = blur + drop

    let model: OverlayModel

    var body: some View {
        let shape = OverlayEdge.shade
        shape.fill(.black)
            .shadow(color: .black.opacity(0.5), radius: Self.blur / 2, y: Self.drop)
            .overlay { shape.fill(.black).blendMode(.destinationOut) }
            .compositingGroup()
            .padding(.bottom, Self.room)
            // As far as the shade: this height has the room in it.
            .visualEffect { [isDown = model.isDown] view, space in
                view.offset(y: isDown ? 0 : -space.size.height)
            }
            .clipped()
            .accessibilityHidden(true)
    }
}

/// The status line, grown into tabs: the overlay's first row, and what the
/// line shows under the pointer.
struct TabRow: View {
    let tabs: [OverlayContent.Tab]
    let width: Double
    let notch: Notch?
    let theme: Theme
    /// Not over a line that is there already.
    var hasLine = true
    let open: (_ project: Int) -> Void

    private var height: Double {
        guard let notch else { return OverlayLayout.tabs }
        return notch.height + (hasLine ? StatusLine.height : 0)
    }

    var body: some View {
        let places = StatusSegment.layout(tabs.map(\.segment), width: width, notch: notch)
        ZStack(alignment: .topLeading) {
            ForEach(Array(zip(tabs, places)), id: \.0.id) { tab, place in
                if hasLine { line(tab, place) }
                Group {
                    if let project = tab.project {
                        Button { open(project) } label: { label(tab) }.buttonStyle(.plain)
                    } else {
                        label(tab)
                    }
                }
                .frame(width: place.labelWidth, height: height)
                .offset(x: place.labelX)
            }
        }
        .frame(maxWidth: .infinity, minHeight: height, maxHeight: height, alignment: .topLeading)
        // The strip beside a housing is black, which would show through.
        .background(notch == nil ? .clear : Color(hex: theme.surface))
    }

    private func isShown(_ tab: OverlayContent.Tab) -> Bool {
        if case .project(_, _, true) = tab.segment { true } else { false }
    }

    /// At the top edge, or under the names beside a housing: where it is
    /// without them.
    private func line(_ tab: OverlayContent.Tab, _ place: StatusSegment.Place) -> some View {
        let color =
            switch tab.segment {
            case .project(_, let color, let shown): theme.project(color).opacity(shown ? 1 : 0.45)
            case .finished: Color(hex: theme.notify)
            case .failed: Color(hex: theme.error)
            case .needsYou: Color(hex: theme.attention)
            case .battery: Color(hex: theme.muted).opacity(StatusSegment.trackOpacity)
            }
        return color
            .overlay(alignment: .trailing) {
                if case .battery(let battery) = tab.segment {
                    Color(hex: battery.lineColor(theme)).frame(width: place.width * battery.level)
                }
            }
            .frame(width: place.width, height: notch == nil && isShown(tab) ? 5 : StatusLine.height)
            .offset(x: place.x, y: notch?.height ?? 0)
    }

    private func label(_ tab: OverlayContent.Tab) -> some View {
        let words = ViewThatFits(in: .horizontal) {
            words(tab, hint: tab.hint)
            words(tab, hint: nil)
        }
        return Group {
            if notch == nil {
                words.frame(height: 28)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
            } else {
                words
                    .padding(.bottom, hasLine ? StatusLine.height : 0)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            }
        }
        .contentShape(.rect)
    }

    /// Of its hint. "full in 1h 35m" is too wide for a laptop's display in the
    /// monospaced one.
    private func font(of tab: OverlayContent.Tab) -> Font {
        if case .battery = tab.segment { .system(size: 12).monospacedDigit() } else { StrataKit.hint }
    }

    private func words(_ tab: OverlayContent.Tab, hint: String?) -> some View {
        let isShown = isShown(tab)
        let color =
            switch tab.segment {
            case .project: isShown ? theme.foreground : theme.text2
            case .finished: theme.text2
            case .failed: theme.error
            case .needsYou: theme.attention
            case .battery(let battery): battery.textColor(theme, normal: theme.text2)
            }
        return HStack(alignment: .firstTextBaseline, spacing: 6) {
            HStack(spacing: 0) {
                Text(verbatim: tab.name)
                Text(verbatim: tab.tail).fixedSize()
            }
            .font(.system(size: 14, weight: isShown ? .medium : .regular))
            .foregroundStyle(Color(hex: color)).layoutPriority(1)
            if let hint {
                Text(verbatim: hint).font(font(of: tab)).foregroundStyle(Color(hex: theme.text3))
            }
        }
        .lineLimit(1)
        .padding(.horizontal, 12)
    }
}

/// One of the tiles beside the clock (shell/overlay/Tile.qml).
private struct OverlayTile: View {
    let tile: OverlayContent.Tile
    let theme: Theme

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Image(systemName: tile.icon).font(.system(size: 13))
                    .foregroundStyle(Color(hex: tile.isOn ? theme.accent : theme.text2))
                    .frame(width: 20)
                Text(verbatim: tile.eyebrow.uppercased()).font(eyebrow).tracking(1.3)
                    .foregroundStyle(Color(hex: theme.text3))
                Spacer(minLength: 0)
                Text(verbatim: tile.aside).font(hint).foregroundStyle(Color(hex: theme.text2))
            }
            .frame(height: 20)
            if tile.meters.isEmpty {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(verbatim: tile.value).font(.system(size: 18, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(color(tile.valueTone))
                    Text(verbatim: tile.unit).font(hint).foregroundStyle(Color(hex: theme.text3))
                }
                if tile.shares.isEmpty {
                    Text(verbatim: tile.detail).font(hint).foregroundStyle(color(tile.detailTone))
                } else {
                    shares
                }
            } else {
                ForEach(tile.meters, id: \.label) { meter($0) }
            }
        }
        .lineLimit(1)
        .padding(12)
        .frame(maxWidth: .infinity, minHeight: 88, maxHeight: 88, alignment: .topLeading)
        .background(
            tile.isOn
                ? Color(hex: theme.accent).opacity(0.16) : Color(hex: theme.surfaceHigh).opacity(0.6),
            in: .rect(cornerRadius: 12)
        )
        .overlay {
            if tile.isOn || tile.isHeld {
                RoundedRectangle(cornerRadius: 12)
                    .strokeBorder(Color(hex: theme.accent).opacity(0.32), lineWidth: 1)
            }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }

    private var shares: some View {
        let total = tile.shares.reduce(0) { $0 + $1.weight }
        return GeometryReader { space in
            let room = space.size.width - 2 * Double(tile.shares.count - 1)
            HStack(spacing: 2) {
                ForEach(Array(tile.shares.enumerated()), id: \.offset) { _, share in
                    theme.project(share.color)
                        .frame(width: max(0, room * share.weight / total))
                }
            }
        }
        .frame(height: 4).clipShape(.capsule)
        .padding(.top, 4)
        .accessibilityHidden(true)
    }

    private func meter(_ meter: OverlayContent.Tile.Meter) -> some View {
        let tone = meter.tone == .normal ? Color(hex: theme.text2) : color(meter.tone)
        return HStack(spacing: 8) {
            Text(verbatim: meter.label).frame(width: 18, alignment: .leading)
            GeometryReader { space in
                ZStack(alignment: .leading) {
                    Color(hex: theme.muted)
                    (meter.tone == .normal ? Color(hex: theme.accent) : tone)
                        .frame(width: space.size.width * meter.level)
                }
                .clipShape(.capsule)
            }
            .frame(height: 4)
            Text(verbatim: meter.text).fixedSize()
        }
        .font(hint).foregroundStyle(tone)
        .frame(height: 18)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            "\(meter.label == "5h" ? "5-hour limit" : "Weekly limit"), \(Int(meter.level * 100))% used")
    }

    private func color(_ tone: OverlayContent.Tone) -> Color {
        switch tone {
        case .normal: Color(hex: theme.foreground)
        case .dim: Color(hex: theme.text3)
        case .accent: Color(hex: theme.accent)
        case .attention: Color(hex: theme.attention)
        case .ok: Color(hex: theme.ok)
        case .warn: Color(hex: theme.warn)
        case .error: Color(hex: theme.error)
        }
    }
}
