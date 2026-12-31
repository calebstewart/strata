import AppKit
import SwiftUI

/// What the overlay needs of the daemon.
public protocol OverlayBackend: AnyObject {
    func open(project id: Int, on monitor: String) async throws
    func show(project id: Int) async throws
    func keepAwake(_ which: AwakeSwitch) async throws
}

extension Daemon: OverlayBackend {}

/// The overlay: a shade on the focused monitor while a key is held.
public final class Overlay {
    public var onOpenSession: (_ project: Int, _ agent: String) -> Void = { _, _ in }
    public var onShownChange: (Bool) -> Void = { _ in }

    /// What was done just before the press may be told of only after it: that
    /// does not close the overlay yet.
    var grace = 0.5

    let hold: OverlayHold
    let model = OverlayModel()
    let panel: OverlayPanel
    private(set) var source = OverlayContent.Source()

    private let backend: any OverlayBackend
    /// Where it shows, asked when it comes up.
    private let place: () -> NSScreen?
    private let battery: () -> Battery?
    private var charge: Battery?
    private var chargeRead = Date.distantPast
    private var drawn = Date.distantPast
    private var monitor = ""
    private var shown = Date.distantPast
    private var isSwitching = false
    private var observers: [(NotificationCenter, any NSObjectProtocol)] = []

    public convenience init(
        backend: any OverlayBackend, theme: Theme, holdDelay: Int, place: @escaping () -> NSScreen?
    ) {
        self.init(
            backend: backend, theme: theme, hold: OverlayHold(delay: Double(holdDelay) / 1000),
            place: place, battery: Battery.read)
    }

    init(
        backend: any OverlayBackend, theme: Theme, hold: OverlayHold,
        place: @escaping () -> NSScreen?, battery: @escaping () -> Battery?
    ) {
        self.backend = backend
        self.hold = hold
        self.place = place
        self.battery = battery
        panel = OverlayPanel(theme: theme, hold: hold, model: model)
        let view = OverlayHost(
            rootView: OverlayView(
                model: model, theme: theme,
                open: { [weak self] in self?.open(project: $0) },
                choose: { [weak self] in self?.choose($0) },
                toggleAwake: { [weak self] in self?.toggleAwake() }))
        view.sizingOptions = []
        panel.contentView = view
        hold.onShow = { [weak self] in self?.show() }
        hold.onHide = { [weak self] in self?.hide($0) }
        hold.onTick = { [weak self] in self?.tick(at: $0) }
    }

    /// The key went down.
    public func press(_ bind: Config.Bind) { hold.press(OverlayHold.Keys.reader(of: bind)) }

    public func release() { hold.release() }

    /// Whatever the key does: another surface comes up.
    public func close() { hold.close("another of strata's keys") }

    public func update(connected: Bool) {
        source.isConnected = connected
        if hold.isShown { draw(at: .now) }
    }

    public func update(_ parts: Parts) {
        let before = focus
        source.update(parts)
        // Something was done with the key held, so it was not for this.
        if hold.isShown, parts.aerospace != nil, focus != before { return moved("the focus moved") }
        if hold.isShown { draw(at: .now) }
    }

    /// The focused monitor, and what each one shows.
    private var focus: [AeroSpace.Monitor] { source.monitors }

    // MARK: what a click does

    /// It closes at once, or a second click would open the project again
    /// before it knows of its first terminal.
    private func open(project: Int) {
        guard hold.isShown else { return }
        let monitor = monitor
        hold.close("a click")
        run { [backend] in try await backend.open(project: project, on: monitor) }
    }

    private func choose(_ chip: OverlayContent.Chip) {
        guard hold.isShown, let project = chip.project else { return }
        hold.close("a click")
        // Home has no agent window.
        if chip.hasTab, source.projects.first(where: { $0.id == project })?.home == false {
            onOpenSession(project, chip.id)
        } else {
            run { [backend] in try await backend.show(project: project) }
        }
    }

    private func run(_ open: @escaping () async throws -> Void) {
        Task { do { try await open() } catch { log("cannot open a project: \(error)") } }
    }

    private func toggleAwake() {
        guard hold.isShown, source.isConnected, !isSwitching, let awake = source.awake else { return }
        isSwitching = true
        source.awakeError = nil
        Task {
            do {
                try await backend.keepAwake(awake.on ? .off : .on)
            } catch {
                log("cannot change keep awake: \(error)")
                source.awakeError = (error as? CallError)?.message ?? "\(error)"
                if hold.isShown { draw(at: .now) }
            }
            isSwitching = false
        }
    }

    // MARK: up and down

    private func show() {
        onShownChange(true)
        source.awakeError = nil
        chargeRead = .distantPast
        shown = .now
        watch()
        guard settle() else { return }
        withAnimation(panel.isStill ? nil : .easeOut(duration: OverlayPanel.slide)) {
            model.isDown = true
        }
    }

    /// Puts it on the focused monitor.
    private func settle() -> Bool {
        guard let screen = place() else {
            hold.close("there is no monitor")
            return false
        }
        monitor = screen.localizedName
        model.layout = OverlayLayout(size: screen.frame.size, notch: screen.notch)
        draw(at: .now)
        panel.show(on: screen, height: height)
        return true
    }

    /// Something was done that the key is not for, unless it was before.
    private func moved(_ why: String) {
        guard hold.isShown else { return }
        if Date.now.timeIntervalSince(shown) < grace { _ = settle() } else { hold.close(why) }
    }

    private var height: Double { model.layout.height(for: model.content.chips.count) }

    private func hide(_ why: String) {
        onShownChange(false)
        // For when it closes too early or too late: whether macOS tells of
        // the key, and repeats it.
        log(
            String(format: "the overlay closed after %.1f s: ", Date.now.timeIntervalSince(shown))
                + "\(why) (seen down: key \(hold.seen.key ? "yes" : "no"), modifiers "
                + "\(hold.seen.modifiers ? "yes" : "no"); presses: \(hold.presses))")
        for (center, observer) in observers { center.removeObserver(observer) }
        observers = []
        withAnimation(panel.isStill ? nil : .easeOut(duration: OverlayPanel.slide)) {
            model.isDown = false
        }
        panel.hide()
    }

    private func tick(at now: Date) {
        // The clock and a timer's seconds.
        if Int(now.timeIntervalSince1970) != Int(drawn.timeIntervalSince1970) { draw(at: now) }
    }

    private func draw(at now: Date) {
        if now.timeIntervalSince(chargeRead) > 5 {
            charge = battery()
            chargeRead = now
        }
        drawn = now
        let content = OverlayContent(source, on: monitor, battery: charge, now: now)
        guard content != model.content else { return }
        model.content = content
        panel.resize(to: height)
    }

    static let locked = Notification.Name("com.apple.screenIsLocked")

    /// What ends a hold whose release may never come, and what shows that
    /// something else was done. Only while it is up.
    private func watch() {
        let workspace = NSWorkspace.shared.notificationCenter
        // `isLate`: it may be of something done before the press.
        let events: [(center: NotificationCenter, name: Notification.Name, why: String, isLate: Bool)] = [
            // No constant names this one.
            (DistributedNotificationCenter.default(), Self.locked, "the screen locked", false),
            (workspace, NSWorkspace.sessionDidResignActiveNotification, "another user", false),
            (workspace, NSWorkspace.willSleepNotification, "the Mac sleeps", false),
            (workspace, NSWorkspace.screensDidSleepNotification, "the screens sleep", false),
            (.default, NSApplication.didChangeScreenParametersNotification, "the monitors changed", true),
            (workspace, NSWorkspace.activeSpaceDidChangeNotification, "another space", true),
            (workspace, NSWorkspace.didActivateApplicationNotification, "another app", true),
        ]
        observers = events.map { center, name, why, isLate in
            let observer = center.addObserver(forName: name, object: nil, queue: .main) {
                [weak self] _ in
                MainActor.assumeIsolated {
                    if isLate { self?.moved(why) } else { self?.hold.close(why) }
                }
            }
            return (center, observer)
        }
    }
}

/// The overlay's window. It never has the keyboard, so keys go on to the app
/// in front.
final class OverlayPanel: NSPanel {
    static let slide = 0.2

    let shadowPanel: OverlayShadowPanel
    private let hold: OverlayHold
    private var leaving: Timer?

    init(theme: Theme, hold: OverlayHold, model: OverlayModel) {
        self.hold = hold
        shadowPanel = OverlayShadowPanel(theme: theme, model: model)
        super.init(
            contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
            defer: false)
        // Over the status line, which it continues.
        level = .init(StripPanel.overMenuBar.rawValue + 1)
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
        shadowPanel.level = level
        shadowPanel.collectionBehavior = collectionBehavior
    }

    override var canBecomeKey: Bool { false }

    /// macOS keeps other windows below the menu bar.
    override func constrainFrameRect(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }

    var isStill: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    func show(on screen: NSScreen, height: Double) {
        leaving?.invalidate()
        leaving = nil
        let area = screen.frame
        setFrame(
            NSRect(x: area.minX, y: area.maxY - height, width: area.width, height: height),
            display: true)
        ignoresMouseEvents = false
        orderFrontRegardless()
        shadowPanel.follow(frame)
        shadowPanel.order(.below, relativeTo: windowNumber)
    }

    /// Only as tall as the shade: this window takes every click in its frame,
    /// also where it is clear.
    func resize(to height: Double) {
        guard isVisible, height != frame.height else { return }
        setFrame(
            NSRect(x: frame.minX, y: frame.maxY - height, width: frame.width, height: height),
            display: true)
        shadowPanel.follow(frame)
    }

    func hide() {
        // Clicks are for what is behind it again, also while it leaves.
        ignoresMouseEvents = true
        if isStill { return leave() }
        let timer = Timer(timeInterval: Self.slide, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.leave() }
        }
        RunLoop.main.add(timer, forMode: .common)
        leaving = timer
    }

    private func leave() {
        orderOut(nil)
        shadowPanel.orderOut(nil)
    }

    override func sendEvent(_ event: NSEvent) {
        if event.type == .leftMouseDown { hold.pointerPressed() }
        super.sendEvent(event)
        if event.type == .leftMouseUp { hold.pointerReleased() }
    }
}

/// The shade's shadow, in a window of its own: the shade's takes every click
/// in its frame, and those below the shade are for what is behind.
final class OverlayShadowPanel: StripPanel {
    init(theme: Theme, model: OverlayModel) {
        super.init(theme: theme)
        isOpaque = false
        backgroundColor = .clear
        ignoresMouseEvents = true
        contentView = InertHost(rootView: OverlayShadow(model: model))
    }

    func follow(_ shade: NSRect) {
        setFrame(
            NSRect(
                x: shade.minX, y: shade.minY - OverlayShadow.room, width: shade.width,
                height: shade.height + OverlayShadow.room),
            display: true)
    }
}

/// Takes the first click, though its window is never the active one.
private final class OverlayHost<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}
