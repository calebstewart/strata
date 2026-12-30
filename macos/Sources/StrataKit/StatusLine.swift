import AppKit
import SwiftUI

/// What the status line of one monitor shows, from left to right: the open
/// projects, and then what the agents want.
nonisolated enum StatusSegment: Equatable, Sendable {
    /// Bright on the monitor that shows it, dim on the others.
    case project(id: Int, color: Int?, shown: Bool)
    /// An agent finished, and its work was not reviewed yet.
    case finished
    case failed
    /// An agent waits for the user. The only one that moves.
    case needsYou

    /// One layer each, so that a change fades.
    enum Key: Hashable, Sendable {
        case project(Int)
        case finished, failed, needsYou
    }

    var key: Key {
        switch self {
        case .project(let id, _, _): .project(id)
        case .finished: .finished
        case .failed: .failed
        case .needsYou: .needsYou
        }
    }

    static func all(projects: [Project], monitor: AeroSpace.Monitor?, agents: [Agent]) -> [Self] {
        // An open project keeps its colour, so its place is kept too. Home and
        // a closed project on show have none, and come last.
        let slots =
            projects
            .filter { $0.open || $0.active || $0.monitor != nil }
            .sorted { ($0.color ?? .max, $0.id) < ($1.color ?? .max, $1.id) }
            .map { project in
                let shown = monitor.map { $0.project == project.id } ?? project.active
                return Self.project(id: project.id, color: project.color, shown: shown)
            }
        var signals: [Self] = []
        if agents.contains(where: \.isFinished) { signals.append(.finished) }
        if agents.contains(where: \.hasFailed) { signals.append(.failed) }
        if agents.contains(where: \.needsYou) { signals.append(.needsYou) }
        return slots + signals
    }

    static let gap = 2.0
    /// The width of an agents' segment, as a share of the line.
    static let share = 0.1

    /// Where each of `segments` is: its start and width. The agents' are at
    /// the right end, and the projects share the rest.
    static func layout(_ segments: [Self], width: Double) -> [(x: Double, width: Double)] {
        let projects = segments.count { if case .project = $0 { true } else { false } }
        let signals = Double(segments.count - projects)
        let signal = width * share
        let gaps = Double(max(0, segments.count - 1)) * gap
        let project =
            projects == 0 ? 0 : max(0, (width - signals * signal - gaps) / Double(projects))
        var x = projects == 0 ? width - signals * signal - gaps : 0
        return segments.map { segment in
            let own = if case .project = segment { project } else { signal }
            defer { x += own + gap }
            return (x, own)
        }
    }
}

/// The status line on every monitor.
public final class StatusLine {
    /// AeroSpace's top gap keeps as much free (nix/macos/aerospace.nix).
    static let height = 3.0

    private let theme: Theme
    /// A project's part of the line was clicked, on the monitor of that name.
    private let open: (Int, String) -> Void
    private var panels: [StatusPanel] = []
    private var projects: [Project] = []
    private var agents: [Agent] = []
    private var monitors: [AeroSpace.Monitor] = []
    private var connected = false

    /// Whether a click switches project. Not while the menu bar shows: its
    /// menus are to be reached at the top edge too.
    public var takesClicks = true {
        didSet { for panel in panels { panel.ignoresMouseEvents = !takesClicks } }
    }

    public init(theme: Theme, open: @escaping (Int, String) -> Void) {
        self.theme = theme
        self.open = open
        NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.place() }
        }
        // Also when an app enters or leaves full screen.
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.activeSpaceDidChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.place() }
        }
        place()
    }

    /// Without the daemon the line is empty: what it showed may be wrong.
    public func update(connected: Bool) {
        self.connected = connected
        draw()
    }

    public func update(_ parts: Parts) {
        projects = parts.projects ?? projects
        agents = parts.agents ?? agents
        monitors = parts.aerospace?.monitors ?? monitors
        draw()
    }

    private func place() {
        let screens = NSScreen.screens
        while panels.count > screens.count { panels.removeLast().close() }
        while panels.count < screens.count {
            panels.append(StatusPanel(theme: theme, open: open))
        }
        let fullScreen = SkyLight.fullScreenDisplays()
        for (panel, screen) in zip(panels, screens) {
            panel.ignoresMouseEvents = !takesClicks
            panel.place(on: screen)
            // Not over a video. No collection behaviour keeps a panel of an
            // app without a Dock icon out of a full-screen space.
            let covered =
                fullScreen.contains(SkyLight.everyDisplay)
                || screen.displayIdentifier.map(fullScreen.contains) ?? false
            if covered { panel.orderOut(nil) } else { panel.orderFrontRegardless() }
        }
        draw()
    }

    private func draw() {
        for panel in panels {
            // Both name a monitor as macOS does, equal ones with a number.
            let monitor = monitors.first { $0.name == panel.monitor }
            panel.line.segments =
                connected
                ? StatusSegment.all(projects: projects, monitor: monitor, agents: agents) : []
        }
    }
}

private final class StatusPanel: NSPanel {
    let line: StatusLineView
    var monitor: String { line.monitor }

    init(theme: Theme, open: @escaping (Int, String) -> Void) {
        line = StatusLineView(theme: theme, open: open)
        super.init(
            contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
            defer: false)
        // Over the menu bar, which comes to the top edge with the pointer
        // even while it cannot be seen.
        level = .statusBar
        collectionBehavior = [
            .canJoinAllSpaces, .stationary, .ignoresCycle,
        ]
        animationBehavior = .none
        backgroundColor = NSColor(Color(hex: theme.surface))
        hasShadow = false
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        // Hiding Strata puts its agent windows away, not this.
        canHide = false
        contentView = line
    }

    /// macOS keeps other windows below the menu bar.
    override func constrainFrameRect(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }

    func place(on screen: NSScreen) {
        line.monitor = screen.localizedName
        let area = screen.frame
        setFrame(
            NSRect(
                x: area.minX, y: area.maxY - StatusLine.height, width: area.width,
                height: StatusLine.height),
            display: true)
    }
}

/// Core Animation draws it, so the pulse costs the app nothing.
final class StatusLineView: NSView {
    var segments: [StatusSegment] = [] {
        didSet { if segments != oldValue { update() } }
    }

    var monitor = ""

    private static let dim: Float = 0.45
    private let theme: Theme
    private let open: (Int, String) -> Void
    private var layers: [StatusSegment.Key: CALayer] = [:]

    init(theme: Theme, open: @escaping (Int, String) -> Void) {
        self.theme = theme
        self.open = open
        super.init(frame: .zero)
        wantsLayer = true
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.update() }
        }
    }

    required init?(coder: NSCoder) { nil }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        update()
    }

    private func update() {
        CATransaction.begin()
        defer { CATransaction.commit() }
        CATransaction.setAnimationDuration(0.12)
        let keys = Set(segments.map(\.key))
        for (key, gone) in layers where !keys.contains(key) {
            gone.removeFromSuperlayer()
            layers[key] = nil
        }
        for (segment, place) in zip(
            segments, StatusSegment.layout(segments, width: bounds.width))
        {
            let layer = layers[segment.key] ?? CALayer()
            // Colours fade; places do not slide.
            let frame = CGRect(x: place.x, y: 0, width: place.width, height: bounds.height)
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            layer.frame = frame
            CATransaction.commit()
            layer.backgroundColor = color(of: segment)
            if case .project(_, _, false) = segment {
                layer.opacity = Self.dim
            } else {
                layer.opacity = 1
            }
            if layer.superlayer == nil {
                self.layer?.addSublayer(layer)
                layers[segment.key] = layer
            }
            if segment == .needsYou { pulse(layer) }
        }
    }

    private func color(of segment: StatusSegment) -> CGColor {
        let color =
            switch segment {
            case .project(_, let color, _): theme.project(color)
            case .finished: Color(hex: theme.notify)
            case .failed: Color(hex: theme.error)
            case .needsYou: Color(hex: theme.attention)
            }
        return NSColor(color).cgColor
    }

    private func pulse(_ layer: CALayer) {
        if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            return layer.removeAnimation(forKey: "pulse")
        }
        guard layer.animation(forKey: "pulse") == nil else { return }
        let pulse = CABasicAnimation(keyPath: "opacity")
        pulse.fromValue = 1
        pulse.toValue = 0.25
        pulse.duration = 0.7
        pulse.autoreverses = true
        pulse.repeatCount = .infinity
        pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        // Else a sleep of the display ends it.
        pulse.isRemovedOnCompletion = false
        layer.add(pulse, forKey: "pulse")
    }

    /// The project at `x`, to go to.
    func project(at x: Double) -> Int? {
        let places = StatusSegment.layout(segments, width: bounds.width)
        for (segment, place) in zip(segments, places) where x >= place.x && x < place.x + place.width {
            if case .project(let id, _, _) = segment { return id }
        }
        return nil
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        // A second open would not know of the terminal the first one starts.
        guard event.clickCount == 1 else { return }
        if let id = project(at: convert(event.locationInWindow, from: nil).x) { open(id, monitor) }
    }
}
