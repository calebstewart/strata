import AppKit
import SwiftUI

/// The timers that rang, as cards in the top right corner until they are
/// answered. Strata's own, not macOS's notifications: those need a
/// permission, and leave by themselves.
public final class RingPanel: NSPanel {
    private let theme: Theme
    private let answer: (_ id: Int, _ snooze: Bool) -> Void
    private var rung: [RungTimer] = []
    /// Where they show, asked when the first one does.
    private let place: () -> NSScreen?
    private let chime: Chime?

    public init(
        theme: Theme, place: @escaping () -> NSScreen?, chime: Chime? = Chime(),
        answer: @escaping (_ id: Int, _ snooze: Bool) -> Void
    ) {
        self.theme = theme
        self.place = place
        self.chime = chime
        self.answer = answer
        super.init(
            contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
            defer: false)
        level = .statusBar
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .stationary]
        animationBehavior = .none
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        // Hiding Strata puts its agent windows away, not this.
        canHide = false
        appearance = NSAppearance(named: theme.dark ? .darkAqua : .aqua)
    }

    /// It must not take the keyboard from what is being typed.
    public override var canBecomeKey: Bool { false }

    public func update(_ now: [RungTimer]) {
        guard now != rung else { return }
        let known = Set(rung.map(\.id))
        let new = now.contains { !known.contains($0.id) }
        rung = now
        guard !now.isEmpty else {
            chime?.stop()
            return orderOut(nil)
        }
        let view = ClickThroughView(rootView: RingCards(rung: now, theme: theme, answer: answer))
        view.setFrameSize(view.fittingSize)
        let screen = isVisible ? self.screen : place()
        contentView = view
        if let area = screen?.visibleFrame {
            let size = view.fittingSize
            setFrame(
                NSRect(
                    x: area.maxX - size.width, y: area.maxY - size.height, width: size.width,
                    height: size.height), display: true)
        }
        orderFrontRegardless()
        if new { chime?.play() }
    }

}

/// A timer's sound, three times, as once is easily missed.
public final class Chime {
    private let sound = NSSound(named: "Glass")
    private var playing: Task<Void, any Error>?

    public init() {}

    func play() {
        stop()
        playing = Task {
            for _ in 0..<3 {
                sound?.stop()
                sound?.play()
                try await Task.sleep(for: .seconds(1.5))
            }
        }
    }

    func stop() {
        playing?.cancel()
        sound?.stop()
    }
}

/// Takes the first click, though its window is never the active one.
private final class ClickThroughView<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

private struct RingCards: View {
    let rung: [RungTimer]
    let theme: Theme
    let answer: (_ id: Int, _ snooze: Bool) -> Void

    var body: some View {
        VStack(spacing: 10) {
            // As many as fit. The others show once these are answered.
            ForEach(rung.prefix(4)) { card($0) }
        }
        .padding(16)
    }

    private func card(_ timer: RungTimer) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: "alarm.fill").foregroundStyle(Color(hex: theme.accent))
                VStack(alignment: .leading, spacing: 3) {
                    Text(timer.summary)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(Color(hex: theme.foreground))
                        .lineLimit(2)
                    Text(timer.body)
                        .font(.system(size: 12))
                        .foregroundStyle(Color(hex: theme.text2))
                }
            }
            HStack(spacing: 8) {
                button("Snooze 5 min") { answer(timer.id, true) }
                button("Dismiss") { answer(timer.id, false) }
            }
        }
        .padding(14)
        .frame(width: 320, alignment: .leading)
        .background(Color(hex: theme.surface).opacity(0.78))
        .glassEffect(.regular, in: .rect(cornerRadius: 14))
        .clipShape(.rect(cornerRadius: 14))
    }

    private func button(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 12))
                .foregroundStyle(Color(hex: theme.foreground))
                .frame(maxWidth: .infinity)
                .padding(.vertical, 6)
                .background(Color(hex: theme.surfaceHigh), in: .rect(cornerRadius: 8))
        }
        .buttonStyle(.plain)
    }
}
