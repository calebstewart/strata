import AppKit
import SwiftUI

/// What the status line of one monitor shows, from left to right: the open
/// projects, then what the agents want, and the battery.
nonisolated enum StatusSegment: Equatable, Sendable {
    /// Bright on the monitor that shows it, dim on the others.
    case project(id: Int, color: Int?, shown: Bool)
    /// An agent finished, and its work was not reviewed yet.
    case finished
    case failed
    /// An agent waits for the user. The only one that moves.
    case needsYou
    /// As much of it is filled as the battery is, from the right.
    case battery(Battery)

    /// One layer each, so that a change fades.
    enum Key: Hashable, Sendable {
        case project(Int)
        case finished, failed, needsYou, battery
    }

    var key: Key {
        switch self {
        case .project(let id, _, _): .project(id)
        case .finished: .finished
        case .failed: .failed
        case .needsYou: .needsYou
        case .battery: .battery
        }
    }

    static func all(
        projects: [Project], monitor: AeroSpace.Monitor?, agents: [Agent], battery: Battery? = nil
    ) -> [Self] {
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
        if let battery { signals.append(.battery(battery)) }
        return slots + signals
    }

    static let gap = 2.0
    /// Of the empty part of the battery's segment, in the theme's `muted`.
    static let trackOpacity = 0.4
    /// The width of an agents' segment, and of the battery's, as a share of the line.
    static let share = 0.1

    /// Where a segment is on the line, and where its name goes: the same, but
    /// for one that a camera housing is in the way of.
    struct Place: Equatable {
        var x: Double
        var width: Double
        var labelX: Double
        var labelWidth: Double
    }

    /// Where each of `segments` is. The agents' and the battery's are at the
    /// right end, and the projects share the rest.
    static func layout(_ segments: [Self], width: Double, notch: Notch? = nil) -> [Place] {
        let projects = segments.count { if case .project = $0 { true } else { false } }
        let signals = Double(segments.count - projects)
        let signal = width * share
        if let notch {
            return layout(
                projects: projects, signals: segments.count - projects, of: signal, width: width,
                around: notch)
        }
        let gaps = Double(max(0, segments.count - 1)) * gap
        let project =
            projects == 0 ? 0 : max(0, (width - signals * signal - gaps) / Double(projects))
        var x = projects == 0 ? width - signals * signal - gaps : 0
        return segments.map { segment in
            let own = if case .project = segment { project } else { signal }
            defer { x += own + gap }
            return Place(x: x, width: own, labelX: x, labelWidth: own)
        }
    }

    /// No name is under the housing: the projects fill the space left of it,
    /// and then what the others leave of the right. The line, which is below
    /// it, has no hole.
    private static func layout(
        projects: Int, signals: Int, of signal: Double, width: Double, around notch: Notch
    ) -> [Place] {
        let free = width - notch.right - Double(signals) * (signal + gap)
        func share(of room: Double, _ count: Int) -> Double {
            count == 0 ? .infinity : max(0, (room - Double(count - 1) * gap) / Double(count))
        }
        // As many on the left as make the narrowest the widest, and the first
        // one always: the line starts there.
        var left = projects
        var most = -1.0
        for count in (min(1, projects)...projects).reversed() {
            let narrowest = min(share(of: notch.left, count), share(of: free, projects - count))
            if narrowest > most { (left, most) = (count, narrowest) }
        }
        var places = (0..<projects).map { index in
            let isLeft = index < left
            let own = isLeft ? share(of: notch.left, left) : share(of: free, projects - left)
            let x =
                isLeft
                ? Double(index) * (own + gap) : notch.right + Double(index - left) * (own + gap)
            return Place(x: x, width: own, labelX: x, labelWidth: own)
        }
        let first = width - Double(signals) * (signal + gap) + gap
        places += (0..<signals).map { index in
            let x = first + Double(index) * (signal + gap)
            return Place(x: x, width: signal, labelX: x, labelWidth: signal)
        }
        guard left > 0 else { return places }
        if left < projects {
            let middle = (notch.left + notch.right) / 2
            let end = places[left].x + places[left].width
            places[left - 1].width = middle - gap / 2 - places[left - 1].x
            places[left].x = middle + gap / 2
            places[left].width = end - places[left].x
        } else {
            places[left - 1].width = (signals > 0 ? first - gap : width) - places[left - 1].x
        }
        return places
    }
}

/// A camera housing, from the left and the top edge of its screen.
nonisolated struct Notch: Equatable, Sendable {
    var left: Double
    /// Where the space beside it goes on.
    var right: Double
    /// Of the strip it is in, where macOS puts no windows.
    var height: Double
}

extension NSScreen {
    var notch: Notch? {
        guard safeAreaInsets.top > 0, let left = auxiliaryTopLeftArea,
            let right = auxiliaryTopRightArea
        else { return nil }
        return Notch(
            left: left.width, right: frame.width - right.width,
            // A menu bar that shows may be a little taller.
            height: max(safeAreaInsets.top, frame.maxY - visibleFrame.maxY))
    }
}

/// The status line on every monitor.
public final class StatusLine {
    /// AeroSpace's top gap keeps as much free (nix/macos/aerospace.nix).
    nonisolated static let height = 3.0

    private let theme: Theme
    /// A project's part of the line was clicked, on the monitor of that name.
    private let open: (Int, String) -> Void
    private var panels: [StatusPanel] = []
    private var source = OverlayContent.Source()
    private var battery = Battery.read()

    /// While the menu bar shows, its menus are to be reached: the line takes
    /// no pointer, and beside a camera housing there is only the line.
    public var isMenuBarHidden = true {
        didSet { if isMenuBarHidden != oldValue { place() } }
    }

    /// The overlay has the names itself.
    public var isOverlayUp = false {
        didSet {
            guard isOverlayUp != oldValue else { return }
            for panel in panels { panel.isOverlayUp = isOverlayUp }
        }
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
        Battery.watch { [weak self] in self?.readBattery() }
        place()
    }

    private func readBattery() {
        let now = Battery.read()
        guard now != battery else { return }
        battery = now
        draw()
    }

    /// Without the daemon the line is empty: what it showed may be wrong.
    public func update(connected: Bool) {
        source.isConnected = connected
        draw()
    }

    public func update(_ parts: Parts) {
        source.update(parts)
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
            // Not over a video. No collection behaviour keeps a panel of an
            // app without a Dock icon out of a full-screen space.
            let covered =
                fullScreen.contains(SkyLight.everyDisplay)
                || screen.displayIdentifier.map(fullScreen.contains) ?? false
            panel.place(on: screen, takesPointer: isMenuBarHidden && !covered)
            if covered { panel.orderOut(nil) } else { panel.orderFrontRegardless() }
        }
        draw()
    }

    private func draw() {
        for panel in panels {
            panel.show(
                source.isConnected
                    ? OverlayContent.tabs(source, on: panel.line.monitor, battery: battery) : [],
                battery: battery)
        }
    }
}

/// A window at the top edge, on every space, that never has the keyboard.
class StripPanel: NSPanel {
    /// The menu bar comes to the top edge with the pointer even while it
    /// cannot be seen, at the level of `.statusBar`. On that level too, it
    /// would then be in front and have the pointer.
    static let overMenuBar = NSWindow.Level(NSWindow.Level.statusBar.rawValue + 1)

    init(theme: Theme) {
        super.init(
            contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
            defer: false)
        level = Self.overMenuBar
        collectionBehavior = [
            .canJoinAllSpaces, .stationary, .ignoresCycle,
        ]
        animationBehavior = .none
        hasShadow = false
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        // Hiding Strata puts its agent windows away, not this.
        canHide = false
        appearance = NSAppearance(named: theme.dark ? .darkAqua : .aqua)
    }

    override var canBecomeKey: Bool { false }

    /// macOS keeps other windows below the menu bar.
    override func constrainFrameRect(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }
}

/// The line of one monitor, with the strip beside its camera housing above
/// it, and its names under the pointer.
final class StatusPanel: StripPanel {
    let line: StatusLineView
    let strip = StripModel()
    let hover: StatusHover
    /// The names, where there is no strip for them.
    let peek: PeekPanel
    private let host: NSView
    private let surface: NSColor

    private let pointer: () -> NSPoint

    var isOverlayUp = false {
        didSet { allow() }
    }

    /// The overlay has the names itself, and without the daemon there are none.
    private func allow() {
        let isAllowed = !isOverlayUp && !strip.tabs.isEmpty
        guard isAllowed != hover.isAllowed else { return }
        hover.isAllowed = isAllowed
        // Nothing tells of a pointer that was there all along.
        if isAllowed, !ignoresMouseEvents, isPointerHere { hover.entered(.line) }
    }

    private var isPointerHere: Bool {
        // At the top edge the pointer is on the frame's own.
        ([self] + (peek.ignoresMouseEvents ? [] : [peek])).contains {
            NSMouseInRect(pointer(), $0.frame, false)
        }
    }

    init(
        theme: Theme, hover: StatusHover = .init(),
        pointer: @escaping () -> NSPoint = { NSEvent.mouseLocation },
        open: @escaping (Int, String) -> Void
    ) {
        self.hover = hover
        self.pointer = pointer
        surface = NSColor(Color(hex: theme.surface))
        line = StatusLineView(theme: theme, open: open)
        peek = PeekPanel(theme: theme, open: open)
        host = InertHost(rootView: StripView(model: strip, theme: theme))
        super.init(theme: theme)
        line.addSubview(host)
        contentView = line
        line.onPointer = { [weak hover] in $0 ? hover?.entered(.line) : hover?.exited(.line) }
        peek.target.onPointer = { [weak hover] in $0 ? hover?.entered(.peek) : hover?.exited(.peek) }
        hover.onChange = { [weak self] in self?.showNames($0) }
        hover.isPointerHere = { [weak self] in self?.isPointerHere ?? false }
        allow()
    }

    /// With `isStrip`, all of the strip that a camera housing is in.
    static func frame(in area: NSRect, notch: Notch?, isStrip: Bool) -> NSRect {
        let above = notch?.height ?? 0
        return NSRect(
            x: area.minX, y: area.maxY - above - StatusLine.height, width: area.width,
            height: StatusLine.height + (isStrip ? above : 0))
    }

    func place(on screen: NSScreen, takesPointer: Bool) {
        place(
            in: screen.frame, notch: screen.notch, monitor: screen.localizedName,
            takesPointer: takesPointer)
    }

    func place(in area: NSRect, notch: Notch?, monitor: String, takesPointer: Bool) {
        let isStrip = notch != nil && takesPointer
        let place = Self.frame(in: area, notch: notch, isStrip: isStrip)
        if place != frame || takesPointer == ignoresMouseEvents { hover.close() }
        line.monitor = monitor
        line.notch = notch
        peek.target.monitor = monitor
        ignoresMouseEvents = !takesPointer
        strip.notch = isStrip ? notch : nil
        strip.width = area.width
        backgroundColor = isStrip ? .black : surface
        setFrame(place, display: true)
        host.isHidden = !isStrip
        host.frame = NSRect(
            x: 0, y: StatusLine.height, width: area.width,
            height: max(0, place.height - StatusLine.height))
        peek.place(in: area)
    }

    /// The strip has the battery beside the time, also without the daemon.
    func show(_ tabs: [OverlayContent.Tab], battery: Battery? = nil) {
        line.segments = tabs.map(\.segment)
        peek.target.segments = line.segments
        if strip.tabs != tabs { strip.tabs = tabs }
        if strip.battery != battery { strip.battery = battery }
        if peek.model.tabs != tabs { peek.model.tabs = tabs }
        allow()
    }

    private func showNames(_ shown: Bool) {
        if strip.notch == nil { return peek.show(shown) }
        withAnimation(StatusHover.isStill ? nil : .easeOut(duration: StatusHover.fade)) {
            strip.isOpen = shown
        }
    }

    override func close() {
        hover.close()
        peek.close()
        super.close()
    }
}

/// Knows which project is under the pointer.
class SegmentTarget: NSView {
    var segments: [StatusSegment] = []
    var notch: Notch?
    var monitor = ""
    var onPointer: (Bool) -> Void = { _ in }
    private let open: (Int, String) -> Void

    init(open: @escaping (Int, String) -> Void) {
        self.open = open
        super.init(frame: .zero)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                owner: self))
    }

    required init?(coder: NSCoder) { nil }

    var places: [StatusSegment.Place] {
        StatusSegment.layout(segments, width: bounds.width, notch: notch)
    }

    /// The project at `point`, to go to. Above the line it is the one whose
    /// name is there, so that none is under a camera housing.
    func project(at point: CGPoint) -> Int? {
        let isLine = notch == nil || point.y < StatusLine.height
        for (segment, place) in zip(segments, places) {
            let (x, width) =
                isLine ? (place.x, place.width) : (place.labelX, place.labelWidth)
            if case .project(let id, _, _) = segment, point.x >= x, point.x < x + width { return id }
        }
        return nil
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseEntered(with event: NSEvent) { onPointer(true) }
    override func mouseExited(with event: NSEvent) { onPointer(false) }

    override func mouseDown(with event: NSEvent) {
        // A second open would not know of the terminal the first one starts.
        guard event.clickCount == 1 else { return }
        if let id = project(at: convert(event.locationInWindow, from: nil)) { open(id, monitor) }
    }
}

/// Core Animation draws it, so the pulse costs the app nothing.
final class StatusLineView: SegmentTarget {
    override var segments: [StatusSegment] {
        didSet { if segments != oldValue { update() } }
    }
    override var notch: Notch? {
        didSet { if notch != oldValue { update() } }
    }

    private static let dim: Float = 0.45
    private let theme: Theme
    private var layers: [StatusSegment.Key: CALayer] = [:]

    init(theme: Theme, open: @escaping (Int, String) -> Void) {
        self.theme = theme
        super.init(open: open)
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
        for (segment, place) in zip(segments, places) {
            let layer = layers[segment.key] ?? CALayer()
            // Colours fade; places do not slide.
            let frame = CGRect(x: place.x, y: 0, width: place.width, height: StatusLine.height)
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            layer.frame = frame
            if case .battery(let battery) = segment { fill(layer, to: battery) }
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

    /// The rest of `layer` is the track.
    private func fill(_ layer: CALayer, to battery: Battery) {
        let charge = layer.sublayers?.first ?? CALayer()
        let width = layer.bounds.width * battery.level
        charge.frame = CGRect(
            x: layer.bounds.width - width, y: 0, width: width, height: layer.bounds.height)
        charge.backgroundColor = NSColor(hex: battery.lineColor(theme)).cgColor
        if charge.superlayer == nil { layer.addSublayer(charge) }
    }

    private func color(of segment: StatusSegment) -> CGColor {
        let color =
            switch segment {
            case .project(_, let color, _): theme.project(color)
            case .finished: Color(hex: theme.notify)
            case .failed: Color(hex: theme.error)
            case .needsYou: Color(hex: theme.attention)
            case .battery: Color(hex: theme.muted).opacity(StatusSegment.trackOpacity)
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
}
