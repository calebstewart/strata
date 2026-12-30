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
        #expect(line.project(at: 0) == 7)
        #expect(line.project(at: 449) == nil, "between two")
        #expect(line.project(at: 460) == 8)
        #expect(line.project(at: 950) == nil)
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
}
