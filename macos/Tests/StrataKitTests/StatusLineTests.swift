import AppKit
import Testing

@testable import StrataKit

@Suite struct StatusLineTests {
    private let home = Project(id: 1, name: "Home", path: "/", monitor: "A", windows: 1, home: true)
    private let first = Project(id: 2, name: "a", path: "/a", active: true, monitor: "B", color: 1)
    private let second = Project(id: 3, name: "b", path: "/b", color: 0)
    private let closed = Project(id: 4, name: "c", path: "/c", open: false)

    private func agent(_ json: String) throws -> Agent {
        try JSONDecoder().decode(Agent.self, from: Data(json.utf8))
    }

    @Test func eachMonitorLightsItsOwnProject() {
        let projects = [home, first, second, closed]
        func segments(_ monitor: AeroSpace.Monitor?) -> [StatusSegment] {
            StatusSegment.all(projects: projects, monitor: monitor, agents: [])
        }
        func expected(lit: Int?) -> [StatusSegment] {
            [(3, 0), (2, 1), (1, nil)].map { .project(id: $0.0, color: $0.1, shown: $0.0 == lit) }
        }
        #expect(segments(.init(name: "A", focused: false, project: 1)) == expected(lit: 1))
        #expect(segments(.init(name: "B", focused: true, project: 2)) == expected(lit: 2))
        // It shows a workspace of no project.
        #expect(segments(.init(name: "B", focused: true)) == expected(lit: nil))
        // One the daemon does not know, or not yet.
        #expect(segments(nil) == expected(lit: 2))
    }

    @Test func aClosedProjectOnShowHasASlot() {
        let shown = Project(id: 4, name: "c", path: "/c", open: false, monitor: "A")
        let segments = StatusSegment.all(
            projects: [shown, second], monitor: .init(name: "A", focused: true, project: 4),
            agents: [])
        #expect(
            segments == [
                .project(id: 3, color: 0, shown: false), .project(id: 4, color: nil, shown: true),
            ])
    }

    @Test func agentsShowWhatTheyWant() throws {
        func signals(_ agents: String...) throws -> [StatusSegment] {
            StatusSegment.all(projects: [], monitor: nil, agents: try agents.map(agent))
        }
        #expect(try signals(#"{"state":"running","awaitingReview":false,"live":null}"#).isEmpty)
        #expect(try signals(#"{"state":"done","awaitingReview":false}"#).isEmpty)
        #expect(try signals(#"{"state":"waiting_input"}"#) == [.needsYou])
        #expect(try signals(#"{"state":"running","live":{"held":[{"from":"x"}]}}"#) == [.needsYou])
        #expect(
            try signals(
                #"{"state":"needs_permission"}"#, #"{"state":"failed"}"#,
                #"{"state":"done","awaitingReview":true}"#, #"{"state":"failed"}"#)
                == [.finished, .failed, .needsYou])
    }

    @Test func theBatteryIsLast() throws {
        func segments(_ battery: Battery?) throws -> [StatusSegment] {
            StatusSegment.all(
                projects: [second], monitor: nil, agents: [try agent(#"{"state":"failed"}"#)],
                battery: battery)
        }
        let others: [StatusSegment] = [.project(id: 3, color: 0, shown: false), .failed]
        #expect(try segments(nil) == others)
        let battery = Battery(percent: 78)
        #expect(try segments(battery) == others + [.battery(battery)])
    }

    @Test func segmentsFillTheLine() {
        let two: [StatusSegment] = [
            .project(id: 1, color: 0, shown: true), .project(id: 2, color: 1, shown: false),
        ]
        let places = StatusSegment.layout(two + [.failed, .needsYou], width: 1000)
        #expect(places.map(\.x) == [0, 399, 798, 900])
        #expect(places.map(\.width) == [397, 397, 100, 100])
        let alone = StatusSegment.layout([.needsYou], width: 1000)
        #expect(alone.map(\.x) == [900])
        #expect(StatusSegment.layout([], width: 1000).isEmpty)
    }

    @Test func aClickFindsItsProject() throws {
        var opened: [String] = []
        let line = StatusLineView(theme: Theme()) { opened.append("\($0) on \($1)") }
        line.monitor = "B"
        line.setFrameSize(.init(width: 1000, height: 3))
        line.segments = [
            .project(id: 7, color: 0, shown: true), .project(id: 8, color: 1, shown: false),
            .needsYou,
        ]
        #expect(line.project(at: .init(x: 0, y: 1)) == 7)
        #expect(line.project(at: .init(x: 449, y: 1)) == nil, "between two")
        #expect(line.project(at: .init(x: 460, y: 1)) == 8)
        #expect(line.project(at: .init(x: 950, y: 1)) == nil)
        for count in 1...2 {
            line.mouseDown(
                with: try #require(
                    NSEvent.mouseEvent(
                        with: .leftMouseDown, location: .init(x: 460, y: 1), modifierFlags: [],
                        timestamp: 0, windowNumber: 0, context: nil, eventNumber: 0,
                        clickCount: count, pressure: 1)))
        }
        #expect(opened == ["8 on B"], "a double click opens once")
    }

    @Test func findsTheDisplaysInFullScreen() {
        func display(_ name: String, _ type: Int) -> [String: Any] {
            ["Display Identifier": name, "Current Space": ["type": type], "Spaces": []]
        }
        #expect(SkyLight.fullScreen(in: [display("A", 0), display("B", 4)]) == ["B"])
        #expect(SkyLight.fullScreen(in: [["Display Identifier": "A"]]).isEmpty)
    }

    @Test func drawsItsColours() throws {
        let theme = Theme()
        let line = StatusLineView(theme: theme) { _, _ in }
        line.setFrameSize(.init(width: 1000, height: 3))
        line.segments = [.project(id: 7, color: 0, shown: true), .finished, .failed, .needsYou]
        let context = try #require(
            CGContext(
                data: nil, width: 1000, height: 3, bitsPerComponent: 8, bytesPerRow: 4000,
                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        try #require(line.layer).render(in: context)
        let pixels = try #require(context.data).assumingMemoryBound(to: UInt8.self)
        func color(_ x: Int) -> String {
            (0..<3).map { String(format: "%02x", pixels[4000 + 4 * x + $0]) }.joined()
        }
        #expect(color(300) == theme.projects[0])
        #expect(color(750) == theme.notify)
        #expect(color(850) == theme.error)
        #expect(color(950) == theme.attention)
    }

    @Test func drawsTheChargeFromTheRight() throws {
        let theme = Theme()
        let line = StatusLineView(theme: theme) { _, _ in }
        line.setFrameSize(.init(width: 1000, height: 3))
        /// In the battery's segment, from 900 to 1000.
        func colors(_ battery: Battery, at places: Int...) throws -> [String] {
            line.segments = [.project(id: 7, color: 0, shown: true), .battery(battery)]
            let context = try #require(
                CGContext(
                    data: nil, width: 1000, height: 3, bitsPerComponent: 8, bytesPerRow: 4000,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            try #require(line.layer).render(in: context)
            let pixels = try #require(context.data).assumingMemoryBound(to: UInt8.self)
            return places.map { x in
                (0..<3).map { String(format: "%02x", pixels[4000 + 4 * x + $0]) }.joined()
            }
        }
        let half = try colors(Battery(percent: 50), at: 940, 960)
        #expect(half[0] != theme.text3 && half[0] != "000000", "the track")
        #expect(half[1] == theme.text3)
        #expect(try colors(Battery(percent: 15), at: 980, 990) == [half[0], theme.warn])
        #expect(try colors(Battery(percent: 8), at: 990, 995) == [half[0], theme.error])
        let charging = Battery(percent: 8, isCharging: true, isPluggedIn: true)
        #expect(try colors(charging, at: 995) == [theme.ok])
        #expect(try colors(Battery(percent: 100), at: 902) == [theme.text3])
    }
}

/// The strip beside a camera housing, and the names under the pointer.
@Suite struct StatusStripTests {
    private let notch = Notch(left: 790, right: 1010, height: 38)
    private let area = NSRect(x: 100, y: 50, width: 1800, height: 1169)

    private func segments(_ projects: Int, _ signals: Int) -> [StatusSegment] {
        (0..<projects).map { .project(id: $0, color: $0, shown: $0 == 0) }
            + [.finished, .failed, .needsYou, .battery(Battery(percent: 78))].prefix(signals)
    }

    private final class Pointer { var at = NSPoint(x: 200, y: 1218) }
    private let pointer = Pointer()

    private func panel(open: @escaping (Int, String) -> Void = { _, _ in }) -> StatusPanel {
        let panel = StatusPanel(
            theme: Theme(), hover: .init(dwell: 0, leave: 0), pointer: { [pointer] in pointer.at },
            open: open)
        panel.alphaValue = 0
        panel.peek.alphaValue = 0
        return panel
    }

    private func tabs(_ segments: [StatusSegment]) -> [OverlayContent.Tab] {
        segments.enumerated().map { .init(segment: $1, name: "tab \($0)", hint: "1 win") }
    }

    private func wait(for condition: () -> Bool) async throws {
        for _ in 0..<100 where !condition() { try await Task.sleep(for: .milliseconds(20)) }
    }

    @Test func noNameIsUnderTheHousing() {
        for projects in 0...12 {
            for signals in 0...4 {
                let all = segments(projects, signals)
                let places = StatusSegment.layout(all, width: 1800, notch: notch)
                #expect(places.count == all.count)
                for place in places {
                    #expect(place.labelWidth > 0)
                    #expect(
                        place.labelX + place.labelWidth <= notch.left + 0.001
                            || place.labelX >= notch.right)
                    #expect(place.x <= place.labelX)
                    #expect(place.x + place.width >= place.labelX + place.labelWidth)
                }
                for (one, next) in zip(places, places.dropFirst()) {
                    #expect(abs(one.x + one.width + StatusSegment.gap - next.x) < 0.001)
                }
                if projects > 0 { #expect(places[0].x == 0) }
                if let last = places.last { #expect(abs(last.x + last.width - 1800) < 0.001) }
            }
        }
    }

    @Test func projectsFillBothSides() {
        func labels(_ projects: Int, _ signals: Int) -> [Double] {
            StatusSegment.layout(segments(projects, signals), width: 1800, notch: notch).map(\.labelX)
        }
        #expect(labels(1, 0) == [0])
        #expect(labels(2, 0) == [0, 1010])
        #expect(labels(3, 0) == [0, 396, 1010], "the left gets the extra one")
        #expect(labels(2, 1) == [0, 1010, 1620])
        #expect(labels(5, 3).filter { $0 < 790 }.count == 4)
        let two = StatusSegment.layout(segments(2, 0), width: 1800, notch: notch)
        #expect(two.map(\.x) == [0, 901] && two.map(\.width) == [899, 899], "they meet under it")
    }

    @Test func theLineIsAgainstTheWindows() {
        func frame(_ notch: Notch?, _ isStrip: Bool) -> NSRect {
            StatusPanel.frame(in: area, notch: notch, isStrip: isStrip)
        }
        #expect(frame(nil, false) == NSRect(x: 100, y: 1216, width: 1800, height: 3))
        #expect(frame(notch, true) == NSRect(x: 100, y: 1178, width: 1800, height: 41))
        #expect(frame(notch, false) == NSRect(x: 100, y: 1178, width: 1800, height: 3))
    }

    @Test func aMenuBarThatShowsHasTheStrip() {
        let panel = panel()
        defer { panel.close() }
        panel.place(in: area, notch: notch, monitor: "A", takesPointer: true)
        #expect(panel.strip.notch == notch && !panel.ignoresMouseEvents)
        #expect(panel.frame.height == 41)
        panel.place(in: area, notch: notch, monitor: "A", takesPointer: false)
        #expect(panel.strip.notch == nil && panel.ignoresMouseEvents)
        #expect(panel.frame.height == 3)
    }

    @Test func aClickInTheStripFindsItsProject() throws {
        let panel = panel()
        defer { panel.close() }
        panel.place(in: area, notch: notch, monitor: "A", takesPointer: true)
        panel.show(tabs(segments(2, 1)))
        let line = panel.line
        #expect(line.project(at: .init(x: 10, y: 30)) == 0)
        #expect(line.project(at: .init(x: 1100, y: 30)) == 1)
        #expect(line.project(at: .init(x: 850, y: 30)) == nil, "under the housing")
        #expect(line.project(at: .init(x: 850, y: 1)) == 0, "the line is below it")
        #expect(line.project(at: .init(x: 1700, y: 30)) == nil)
        #expect(line.hitTest(.init(x: 10, y: 30)) === line, "what is drawn there takes no click")
    }

    @Test func restingOnItShowsTheNames() async throws {
        let hover = StatusHover(dwell: 0.05, leave: 0.05)
        var changes: [Bool] = []
        hover.onChange = { changes.append($0) }
        hover.entered(.line)
        hover.exited(.line)
        try await Task.sleep(for: .milliseconds(150))
        #expect(changes.isEmpty, "it only crossed")
        hover.entered(.line)
        #expect(!hover.isOpen)
        try await wait { hover.isOpen }
        // From the line to the names under it.
        hover.exited(.line)
        hover.entered(.peek)
        try await Task.sleep(for: .milliseconds(150))
        #expect(changes == [true])
        hover.exited(.peek)
        try await wait { !hover.isOpen }
        #expect(changes == [true, false])
    }

    @Test func theOverlayHasTheNamesItself() async throws {
        let hover = StatusHover(dwell: 0, leave: 0)
        hover.entered(.line)
        try await wait { hover.isOpen }
        #expect(hover.isOpen)
        hover.isAllowed = false
        #expect(!hover.isOpen)
        hover.entered(.line)
        try await Task.sleep(for: .milliseconds(60))
        #expect(!hover.isOpen)
    }

    @Test func aStripShowsTheNamesInPlace() async throws {
        let panel = panel()
        defer { panel.close() }
        panel.place(in: area, notch: notch, monitor: "A", takesPointer: true)
        panel.show(tabs(segments(2, 0)))
        panel.hover.entered(.line)
        try await wait { panel.strip.isOpen }
        #expect(panel.strip.isOpen && !panel.peek.isVisible)
        // Another monitor's project is drawn without closing it.
        panel.place(in: area, notch: notch, monitor: "A", takesPointer: true)
        #expect(panel.strip.isOpen)
        panel.place(in: area, notch: notch, monitor: "A", takesPointer: false)
        #expect(!panel.strip.isOpen)
    }

    @Test func aLineShowsTheNamesUnderIt() async throws {
        var opened: [String] = []
        let panel = panel { opened.append("\($0) on \($1)") }
        defer { panel.close() }
        panel.place(in: area, notch: nil, monitor: "B", takesPointer: true)
        panel.show(tabs(segments(2, 0)))
        #expect(panel.peek.ignoresMouseEvents && !panel.peek.isVisible)
        panel.hover.entered(.line)
        try await wait { panel.peek.isVisible }
        #expect(panel.peek.isVisible && !panel.peek.ignoresMouseEvents)
        #expect(panel.peek.frame.maxY == panel.frame.minY, "right below the line")
        #expect(panel.peek.frame.height == 33)
        for count in 1...2 {
            panel.peek.target.mouseDown(
                with: try #require(
                    NSEvent.mouseEvent(
                        with: .leftMouseDown, location: .init(x: 1000, y: 10), modifierFlags: [],
                        timestamp: 0, windowNumber: 0, context: nil, eventNumber: 0,
                        clickCount: count, pressure: 1)))
        }
        #expect(opened == ["1 on B"])
        panel.hover.exited(.line)
        try await wait { !panel.peek.isVisible }
        #expect(!panel.peek.isVisible && panel.peek.ignoresMouseEvents)
    }

    /// Else the unseen menu bar has the pointer, but for the line below it.
    @Test func theMenuBarIsNotInFront() {
        let panel = panel()
        defer { panel.close() }
        #expect(panel.level > .statusBar && panel.peek.level > .statusBar)
        let overlay = OverlayPanel(theme: Theme(), hold: OverlayHold(delay: 0), model: OverlayModel())
        #expect(overlay.level > panel.level)
    }

    @Test func withoutNamesNothingShows() async throws {
        let panel = panel()
        defer { panel.close() }
        panel.place(in: area, notch: nil, monitor: "A", takesPointer: true)
        panel.hover.entered(.line)
        try await Task.sleep(for: .milliseconds(60))
        #expect(!panel.hover.isOpen && !panel.peek.isVisible)
        // The daemon is back, with the pointer still there, and goes again.
        panel.show(tabs(segments(2, 0)))
        try await wait { panel.hover.isOpen }
        #expect(panel.hover.isOpen)
        panel.show([])
        #expect(!panel.hover.isOpen && panel.peek.ignoresMouseEvents)
    }

    @Test func aPointerThatLeftUnseenClosesIt() async throws {
        let panel = panel()
        defer { panel.close() }
        panel.place(in: area, notch: nil, monitor: "A", takesPointer: true)
        panel.show(tabs(segments(2, 0)))
        try await wait { panel.hover.isOpen }
        #expect(panel.hover.isOpen)
        // On the names, below the line.
        pointer.at.y = 1200
        try await Task.sleep(for: .milliseconds(500))
        #expect(panel.hover.isOpen)
        pointer.at.y = 600
        try await wait { !panel.hover.isOpen }
        #expect(!panel.hover.isOpen)
        // Gone before the names showed, as when the overlay closes.
        pointer.at.y = 1218
        panel.isOverlayUp = true
        panel.isOverlayUp = false
        pointer.at.y = 600
        try await Task.sleep(for: .milliseconds(60))
        #expect(!panel.hover.isOpen)
    }

    @Test func theFirstProjectIsOnTheLeftWhateverItsRoom() {
        let places = StatusSegment.layout(
            segments(1, 0), width: 1512, notch: Notch(left: 663, right: 848, height: 32))
        #expect(places == [.init(x: 0, width: 1512, labelX: 0, labelWidth: 663)])
    }

    @Test func atRestItNamesTheProjectOnShow() {
        #expect(StripView.project(of: tabs(segments(2, 1))) == "tab 0")
        #expect(StripView.project(of: tabs([.project(id: 1, color: 0, shown: false)])) == nil)
        #expect(StripView.project(of: []) == nil)
    }

    @Test func theStripHasTheBatteryWithoutTheDaemon() {
        let panel = panel()
        defer { panel.close() }
        panel.place(in: area, notch: notch, monitor: "A", takesPointer: true)
        panel.show([], battery: Battery(percent: 78))
        #expect(panel.strip.battery?.percent == 78)
        #expect(!panel.hover.isAllowed && panel.line.segments.isEmpty)
        panel.show([])
        #expect(panel.strip.battery == nil)
    }

    @Test func theOverlaysNamesAreInTheStrip() {
        let plain = OverlayLayout(size: .init(width: 1800, height: 1169))
        let notched = OverlayLayout(size: .init(width: 1800, height: 1169), notch: notch)
        #expect(plain.tabRow == 36 && notched.tabRow == 41)
        #expect(notched.height(for: 3) == plain.height(for: 3) + 5)
    }
}
