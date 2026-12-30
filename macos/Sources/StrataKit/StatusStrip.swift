import AppKit
import SwiftUI

/// Whether the names of the line's parts show: once the pointer has rested on
/// it, and until it has left (shell/StatusLine.qml).
final class StatusHover {
    enum Part { case line, peek }

    static let fade = 0.12
    static var isStill: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    /// So that crossing the line does not flash them.
    private let dwell: Double
    /// Also on the way from the line to the names under it.
    private let leave: Double
    private var pointer: Set<Part> = []
    private var timer: Timer?

    private(set) var isOpen = false {
        didSet { if isOpen != oldValue { onChange(isOpen) } }
    }
    var onChange: (Bool) -> Void = { _ in }
    /// Asked before the names show and while they do: macOS does not tell of
    /// a pointer that left before it knew that it was there.
    var isPointerHere: () -> Bool = { true }
    var isAllowed = true {
        didSet { if !isAllowed { close() } }
    }

    init(dwell: Double = 0.15, leave: Double = 0.12) {
        self.dwell = dwell
        self.leave = leave
    }

    func entered(_ part: Part) {
        guard isAllowed else { return }
        pointer.insert(part)
        settle()
    }

    func exited(_ part: Part) {
        pointer.remove(part)
        settle()
    }

    func close() {
        pointer = []
        timer?.invalidate()
        timer = nil
        isOpen = false
    }

    private func settle() {
        timer?.invalidate()
        timer = nil
        let opens = !pointer.isEmpty
        guard opens != isOpen else {
            if isOpen { watch() }
            return
        }
        wait(opens ? dwell : leave) { [weak self] in
            guard let self else { return }
            guard opens else { return isOpen = false }
            guard isPointerHere() else { return pointer = [] }
            isOpen = true
            watch()
        }
    }

    /// Only while the names show.
    private func watch() {
        wait(0.2) { [weak self] in
            guard let self else { return }
            if !isPointerHere() { pointer = [] }
            settle()
        }
    }

    private func wait(_ seconds: Double, then act: @escaping @MainActor @Sendable () -> Void) {
        timer?.invalidate()
        let timer = Timer(timeInterval: seconds, repeats: false) { _ in
            MainActor.assumeIsolated { act() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }
}

/// What a strip or a peek draws.
@Observable
final class StripModel {
    var tabs: [OverlayContent.Tab] = []
    /// `nil` without one.
    var battery: Battery?
    var width = 0.0
    var notch: Notch?
    /// The names show.
    var isOpen = false
}

/// The strip beside a camera housing, which no window can use: the project,
/// the battery and the time, and under the pointer the overlay's tabs.
struct StripView: View {
    let model: StripModel
    let theme: Theme

    var body: some View {
        if let notch = model.notch {
            ZStack {
                TimelineView(.everyMinute) { rest(notch, now: $0.date) }
                    .opacity(model.isOpen ? 0 : 1)
                TabRow(
                    tabs: model.tabs, width: model.width, notch: notch, theme: theme,
                    hasLine: false, open: { _ in }
                )
                .opacity(model.isOpen ? 1 : 0)
                .accessibilityHidden(!model.isOpen)
            }
            .frame(width: model.width, height: notch.height)
            .background(.black)
        }
    }

    /// White, whatever the theme: it is on black, as the housing is.
    private func rest(_ notch: Notch, now: Date) -> some View {
        HStack(spacing: 0) {
            Text(verbatim: Self.project(of: model.tabs) ?? "")
                .padding(.horizontal, 12)
                .frame(width: notch.left, alignment: .leading)
            Spacer(minLength: 0)
            HStack(spacing: 10) {
                if let battery = model.battery {
                    Text(verbatim: "\(battery.percent)%").monospacedDigit()
                        .foregroundStyle(
                            battery.isLow
                                ? Color(hex: battery.textColor(theme.onBlack, normal: theme.text3))
                                : .white.opacity(0.65))
                        .accessibilityLabel("Battery \(battery.percent)%")
                }
                Text(verbatim: Self.date(now)).foregroundStyle(.white.opacity(0.65))
                Text(verbatim: TimerRequest.clock(now)).monospacedDigit()
            }
            .padding(.horizontal, 12)
            .frame(width: model.width - notch.right, alignment: .trailing)
        }
        .font(.system(size: 14, weight: .medium))
        .foregroundStyle(.white)
        .lineLimit(1)
        .frame(maxHeight: .infinity)
    }

    /// The one this monitor shows.
    static func project(of tabs: [OverlayContent.Tab]) -> String? {
        tabs.first { if case .project(_, _, true) = $0.segment { true } else { false } }?.name
    }

    static func date(_ date: Date) -> String {
        date.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated))
    }
}

/// The names under the line of a monitor without a camera housing, over the
/// windows (shell/StatusPeek.qml).
final class PeekPanel: StripPanel {
    let target: SegmentTarget
    let model = StripModel()
    private var leaving: Timer?

    init(theme: Theme, open: @escaping (Int, String) -> Void) {
        target = SegmentTarget(open: open)
        super.init(theme: theme)
        isOpaque = false
        backgroundColor = .clear
        ignoresMouseEvents = true
        let host = InertHost(rootView: PeekView(model: model, theme: theme))
        host.autoresizingMask = [.width, .height]
        target.addSubview(host)
        contentView = target
    }

    /// Below the line, which it comes out from behind.
    func place(in area: NSRect) {
        model.width = area.width
        setFrame(
            NSRect(
                x: area.minX, y: area.maxY - OverlayLayout.tabs, width: area.width,
                height: OverlayLayout.tabs - StatusLine.height),
            display: true)
        target.subviews.first?.frame = target.bounds
    }

    func show(_ shown: Bool) {
        leaving?.invalidate()
        leaving = nil
        // Clicks are for what is behind it again, also while it leaves.
        ignoresMouseEvents = !shown
        if shown { orderFrontRegardless() }
        withAnimation(StatusHover.isStill ? nil : .easeOut(duration: StatusHover.fade)) {
            model.isOpen = shown
        }
        guard !shown else { return }
        if StatusHover.isStill { return orderOut(nil) }
        let timer = Timer(timeInterval: StatusHover.fade, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.orderOut(nil) }
        }
        RunLoop.main.add(timer, forMode: .common)
        leaving = timer
    }
}

struct PeekView: View {
    let model: StripModel
    let theme: Theme

    var body: some View {
        let shape = UnevenRoundedRectangle.rect(bottomLeadingRadius: 16, bottomTrailingRadius: 16)
        TabRow(tabs: model.tabs, width: model.width, notch: nil, theme: theme, open: { _ in })
            .background(Color(hex: theme.surface).opacity(0.82))
            .glassEffect(.regular, in: shape)
            .clipShape(shape)
            .offset(y: -StatusLine.height - (model.isOpen ? 0 : OverlayLayout.tabs))
            .frame(maxHeight: .infinity, alignment: .top)
            .clipped()
    }
}

/// Only draws: the pointer is for the view it is in.
final class InertHost<Content: View>: NSHostingView<Content> {
    required init(rootView: Content) {
        super.init(rootView: rootView)
        sizingOptions = []
        // Its window is partly in the strip that macOS keeps views out of.
        safeAreaRegions = []
    }

    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
