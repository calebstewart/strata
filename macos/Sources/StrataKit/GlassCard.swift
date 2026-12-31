import AppKit
import SwiftUI

/// The shadow of what floats over the work (nix/theme.nix's `glass.shadow`).
nonisolated enum GlassShadow {
    static let blur = 40.0
    static let drop = 16.0
    /// How far it reaches below what casts it, and no further elsewhere.
    static let room = blur + drop
}

extension Theme {
    /// The hairline round what floats over the work. An agent window has
    /// nearly the same colour, and is too dark for a shadow alone to show.
    var edge: Color { Color(hex: text3).opacity(0.55) }
}

extension View {
    /// The shadow of a black shape, without what would be under the shape and
    /// darken its glass.
    func onlyShadow() -> some View {
        shadow(color: .black.opacity(0.5), radius: GlassShadow.blur / 2, y: GlassShadow.drop)
            .overlay { blendMode(.destinationOut) }
            .compositingGroup()
    }

    /// The glass of a card in a `CardPanel`, which casts its shadow.
    func glassCard(_ theme: Theme, id: Int = 0, in cards: CardFrames) -> some View {
        background(Color(hex: theme.surface).opacity(0.78))
            .glassEffect(.regular, in: CardFrames.shape)
            .clipShape(CardFrames.shape)
            .overlay { CardFrames.shape.strokeBorder(theme.edge).allowsHitTesting(false) }
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { cards.frames[id] = $0 }
    }
}

/// Where a panel's cards are in it: its window is larger.
@Observable
final class CardFrames {
    static let shape = RoundedRectangle(cornerRadius: 14)

    var frames: [Int: CGRect] = [:]
}

private struct CardShadows: View {
    let cards: CardFrames

    var body: some View {
        // Of all at once, or one's would darken the next.
        ZStack(alignment: .topLeading) {
            ForEach(cards.frames.sorted { $0.key < $1.key }, id: \.key) { _, frame in
                CardFrames.shape.fill(.black)
                    .frame(width: frame.width, height: frame.height)
                    .offset(x: frame.minX, y: frame.minY)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onlyShadow()
        .padding(GlassShadow.room)
        .accessibilityHidden(true)
    }
}

/// A shadow, in a window of its own that no click is for: another's would
/// take those on its shadow.
class ShadowPanel: StripPanel {
    init(theme: Theme, _ shadow: some View) {
        super.init(theme: theme)
        isOpaque = false
        backgroundColor = .clear
        ignoresMouseEvents = true
        contentView = InertHost(rootView: shadow)
    }

    /// Just behind `window`, wherever that is.
    func show(behind window: NSWindow) {
        level = window.level
        collectionBehavior = window.collectionBehavior
        canHide = window.canHide
        order(.below, relativeTo: window.windowNumber)
    }
}

/// A clear window with glass cards in it.
public class CardPanel: NSPanel {
    let cards = CardFrames()
    let shadowPanel: ShadowPanel

    init(contentRect: NSRect, theme: Theme) {
        shadowPanel = ShadowPanel(theme: theme, CardShadows(cards: cards))
        super.init(
            contentRect: contentRect, styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered, defer: false)
        animationBehavior = .none
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        appearance = NSAppearance(named: theme.dark ? .darkAqua : .aqua)
        // macOS moves it too, when a monitor goes.
        for change in [NSWindow.didMoveNotification, NSWindow.didResizeNotification] {
            NotificationCenter.default.addObserver(
                self, selector: #selector(placeShadow), name: change, object: self)
        }
    }

    @objc private func placeShadow() {
        shadowPanel.setFrame(
            frame.insetBy(dx: -GlassShadow.room, dy: -GlassShadow.room), display: true)
    }

    public override func makeKeyAndOrderFront(_ sender: Any?) {
        super.makeKeyAndOrderFront(sender)
        showShadow()
    }

    public override func orderFrontRegardless() {
        super.orderFrontRegardless()
        showShadow()
    }

    private func showShadow() {
        placeShadow()
        shadowPanel.show(behind: self)
    }

    public override func orderOut(_ sender: Any?) {
        super.orderOut(sender)
        shadowPanel.orderOut(sender)
    }
}
