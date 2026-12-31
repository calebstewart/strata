import AppKit
import SwiftUI
import Testing

@testable import StrataKit

@Suite(.serialized, .enabled(if: !NSScreen.screens.isEmpty)) struct GlassCardTests {
    private func rung(_ ids: ClosedRange<Int>) throws -> [RungTimer] {
        try ids.map {
            try JSONDecoder().decode(
                RungTimer.self, from: Data(#"{"id":\#($0),"summary":"Tea","body":"5 min"}"#.utf8))
        }
    }

    private func settled(_ isDone: () -> Bool) async throws -> Bool {
        for _ in 0..<60 where !isDone() { try await Task.sleep(for: .milliseconds(50)) }
        return isDone()
    }

    @Test func aPanelsShadowTakesNoClicksAndFollowsIt() async throws {
        let panel = CardPanel(contentRect: NSRect(x: 0, y: 0, width: 300, height: 400), theme: Theme())
        let shadow = panel.shadowPanel
        panel.alphaValue = 0
        shadow.alphaValue = 0
        panel.level = .modalPanel
        panel.contentView = NSHostingView(
            rootView: Color.clear.frame(width: 200, height: 100).glassCard(Theme(), in: panel.cards)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top))
        panel.orderFrontRegardless()
        #expect(shadow.isVisible && shadow.ignoresMouseEvents && shadow.level == .modalPanel)
        #expect(shadow.frame == panel.frame.insetBy(dx: -56, dy: -56))
        panel.setFrameOrigin(NSPoint(x: 40, y: 60))
        #expect(shadow.frame == panel.frame.insetBy(dx: -56, dy: -56))
        // The card's place in it, from the top.
        #expect(try await settled { panel.cards.frames == [0: CGRect(x: 50, y: 0, width: 200, height: 100)] })
        panel.orderOut(nil)
        #expect(!shadow.isVisible)
    }

    @Test func onlyTheTimersThatShowCastOne() async throws {
        let panel = RingPanel(theme: Theme(), place: { NSScreen.screens[0] }, chime: nil) { _, _ in }
        panel.alphaValue = 0
        panel.shadowPanel.alphaValue = 0
        panel.update(try rung(1...5))
        #expect(try await settled { Set(panel.cards.frames.keys) == [1, 2, 3, 4] })
        panel.update(try rung(2...3))
        #expect(try await settled { Set(panel.cards.frames.keys) == [2, 3] })
        #expect(panel.shadowPanel.isVisible)
        panel.update([])
        #expect(!panel.shadowPanel.isVisible)
    }
}
