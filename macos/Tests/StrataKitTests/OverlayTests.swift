import AppKit
import Carbon.HIToolbox
import SwiftUI
import Testing

@testable import StrataKit

/// A key to hold, as the keyboard and Carbon tell of it.
@MainActor private final class HeldKey {
    var keys = OverlayHold.Keys(key: true, modifiers: true)
    var isButtonDown = false
    var log: [String] = []
    var why = ""
    /// macOS may not say, as in a password field.
    var isSecret = false
    let hold: OverlayHold
    let start = Date(timeIntervalSince1970: 1_800_000_000)

    init(delay: Double = 0) {
        var button = { false }
        hold = OverlayHold(delay: delay, isButtonDown: { button() })
        button = { [unowned self] in isButtonDown }
        hold.onShow = { [unowned self] in log.append("show") }
        hold.onHide = { [unowned self] in
            log.append("hide")
            why = $0
        }
    }

    func press() { hold.press(at: start) { [unowned self] in isSecret ? nil : keys } }
    func press(_ after: Double) {
        hold.press(at: start.addingTimeInterval(after)) { [unowned self] in isSecret ? nil : keys }
    }
    func tick(_ after: Double) { hold.tick(at: start.addingTimeInterval(after)) }
}

@Suite struct OverlayHoldTests {
    @Test func showsWhileItsKeyIsHeld() {
        let key = HeldKey()
        #expect(!key.hold.isRunning)
        key.press()
        #expect(key.log == ["show"] && key.hold.isRunning)
        // The key repeating is no second press.
        key.press()
        key.tick(1)
        #expect(key.log == ["show"])
        key.hold.release()
        #expect(key.log == ["show", "hide"])
        #expect(!key.hold.isRunning, "nothing runs while it is hidden")
        key.hold.release()
        key.press()
        #expect(key.log == ["show", "hide", "show"] && key.why == "the key was released")
        key.hold.release()
    }

    @Test func waitsForTheDelay() {
        let key = HeldKey(delay: 0.3)
        key.press()
        key.tick(0.2)
        #expect(key.log.isEmpty)
        key.hold.release()
        key.tick(0.4)
        #expect(key.log.isEmpty && !key.hold.isRunning, "a tap shows nothing")
        key.press()
        key.tick(0.31)
        #expect(key.log == ["show"])
        key.hold.release()
        // The release never came, and the key is up by then.
        key.press()
        key.keys = .init(key: false, modifiers: false)
        key.tick(0.31)
        #expect(key.log == ["show", "hide"] && !key.hold.isRunning)
    }

    /// Whichever comes up first, and though Carbon says nothing.
    @Test func aMissedReleaseHidesIt() {
        for up in [OverlayHold.Keys(key: false, modifiers: true), .init(key: true, modifiers: false)] {
            let key = HeldKey()
            key.press()
            key.tick(0.05)
            #expect(key.log == ["show"])
            key.keys = up
            key.tick(0.1)
            #expect(key.log == ["show", "hide"] && !key.hold.isRunning)
        }
    }

    /// macOS may not tell which keys are down.
    @Test func aKeyNeverSeenDownIsNotUp() {
        let key = HeldKey()
        key.keys = .init(key: false, modifiers: false)
        key.press()
        key.tick(19.9)
        #expect(key.log == ["show"])
        // Still not for ever.
        key.tick(20)
        #expect(key.log == ["show", "hide"] && key.why == "it was up for 20 s")
        key.tick(40)
        #expect(!key.hold.isRunning, "nor does looking for the release go on")
    }

    /// Whether or not macOS repeats the press.
    @Test func closedDuringAHoldItWaitsForTheRelease() {
        let key = HeldKey()
        func close(_ after: Double) {
            key.press(after)
            #expect(key.hold.isShown)
            key.hold.close("a click", at: key.start.addingTimeInterval(after))
        }
        close(0)
        for after in stride(from: 1.8, to: 6, by: 0.1) {
            key.tick(after)
            key.press(after)
        }
        #expect(!key.hold.isShown, "the key repeats")
        key.hold.release()
        #expect(!key.hold.isRunning)

        close(6)
        key.keys.key = false
        key.tick(6.1)
        #expect(!key.hold.isRunning)
        // The release was missed, but it was seen to be up.
        key.keys.key = true
        close(6.2)

        // Nothing told that it came up.
        key.isSecret = true
        key.press(8.1)
        #expect(!key.hold.isShown)
        key.press(10.2)
        #expect(key.hold.isShown)
        key.hold.release()
        #expect(!key.hold.isRunning)
    }

    @Test func aPasswordFieldDoesNotEndIt() {
        let key = HeldKey()
        key.press()
        key.tick(0.05)
        key.isSecret = true
        key.keys = .init(key: false, modifiers: false)
        key.tick(1)
        #expect(key.hold.isShown)
        key.isSecret = false
        key.tick(1.05)
        #expect(!key.hold.isShown && key.why == "the keyboard says the key is up")
    }

    @Test func aClickOutlastsTheKey() {
        let key = HeldKey()
        key.press()
        key.isButtonDown = true
        key.hold.pointerPressed(at: key.start)
        key.hold.release()
        key.keys = .init(key: false, modifiers: false)
        key.tick(1)
        #expect(key.log == ["show"])
        key.hold.pointerReleased()
        #expect(key.log == ["show", "hide"])

        // Its end is missed too. The first look may only be early.
        key.keys = .init(key: true, modifiers: true)
        key.press()
        key.hold.pointerPressed(at: key.start)
        key.hold.release()
        key.isButtonDown = false
        key.tick(1)
        #expect(key.hold.isShown)
        key.tick(1.05)
        #expect(!key.hold.isShown && !key.hold.isRunning)
    }

    /// With the real timer, and nobody who calls `tick`.
    @Test func looksByItself() async throws {
        let key = HeldKey()
        key.press()
        key.keys.key = false
        for _ in 0..<100 where key.hold.isShown { try await Task.sleep(for: .milliseconds(20)) }
        #expect(!key.hold.isShown)
    }
}

@Suite struct OverlayContentTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func parts(_ json: String) throws -> Parts {
        try JSONDecoder().decode(Parts.self, from: Data(json.utf8))
    }

    private func source(_ json: String) throws -> OverlayContent.Source {
        var source = OverlayContent.Source()
        source.isConnected = true
        source.update(try parts(json))
        return source
    }

    private func content(_ json: String, battery: Battery? = nil) throws -> OverlayContent {
        OverlayContent(try source(json), on: "A", battery: battery, now: now)
    }

    @Test func namesTheStatusLine() throws {
        let content = try content(
            #"""
            {"projects":[
              {"id":1,"name":"Home","path":"/","open":true,"active":false,"windows":0,"home":true},
              {"id":2,"name":"strata","path":"/s","open":true,"active":true,"windows":2,"home":false,"color":0}],
             "aerospace":{"monitors":[{"name":"A","focused":true,"project":2}]},
             "agents":[{"id":"a","state":"waiting_input","title":"Fix it","hosted":true},
                       {"id":"b","state":"failed","hosted":true},{"id":"c","state":"failed","hosted":true}]}
            """#)
        #expect(content.tabs.map(\.name) == ["strata", "Home", "2 failed", "Fix it"])
        #expect(content.tabs.map(\.tail) == ["", "", "", " needs you"])
        #expect(content.tabs.map(\.hint) == ["2 win", "idle", nil, nil])
        #expect(content.tabs.map(\.project) == [2, 1, nil, nil])
        #expect(content.tabs[0].segment == .project(id: 2, color: 0, shown: true))
    }

    @Test func namesTheBattery() throws {
        let charging = Battery(percent: 64, isCharging: true, isPluggedIn: true, minutes: 65)
        let tab = try content("{}", battery: charging).tabs.last
        #expect(tab?.name == "64%" && tab?.hint == "full in 1h 5m" && tab?.project == nil)
        #expect(try content("{}").tabs.isEmpty)
    }

    @Test func aChipForEachAgent() throws {
        let chips = try content(
            #"""
            {"agents":[
              {"id":"i","projectId":1,"state":"running","intake":true},
              {"id":"a","projectId":1,"state":"running","title":"Tests","hosted":true,"live":{"tool":"Bash: make"}},
              {"id":"b","projectId":1,"state":"done","name":"dir","hosted":false,"awaitingReview":true},
              {"id":"c","projectId":1,"state":"needs_permission","title":"Docs","detail":"Edit a.md","hosted":true},
              {"id":"d","projectId":1,"state":"idle","title":"Gone","hosted":false,"handedOffAt":5}]}
            """#
        ).chips
        #expect(chips.map(\.id) == ["c", "a", "b", "d"], "those that wait come first")
        #expect(chips.map(\.title) == ["Docs", "Tests", "dir", "Gone"])
        #expect(chips.map(\.state) == ["Waiting on you", "Working", "Done · review", "Handed off"])
        #expect(chips.map(\.detail).prefix(2) == ["Edit a.md", "Bash: make"])
        #expect(chips.map(\.hasTab) == [true, true, false, true], "one in a terminal has no tab")
    }

    @Test func keepAwake() throws {
        func tile(_ awake: String) throws -> OverlayContent.Tile { try content("{\"awake\":\(awake)}").tiles[0] }
        #expect(try tile(#"{"on":false,"until":null,"holders":[]}"#).value == "Off")
        let held = try tile(#"{"on":false,"until":null,"holders":[{"app":"Tests","held":true},{"app":"x","held":false}]}"#)
        #expect(held.value == "Held" && held.isHeld && held.detail == "by Tests")
        let on = try tile(#"{"on":true,"until":1800005400000,"holders":[{"app":"Tests","held":true}]}"#)
        #expect(on.isOn && on.detail.hasPrefix("1 h 30 min left · until ") && on.detail.hasSuffix(" · +1 session"))
    }

    @Test func timersShowOnlyWhileOneRuns() throws {
        #expect(try content(#"{"timers":[]}"#).tiles.map(\.kind) == [.awake, .spend])
        let tile = try content(
            #"""
            {"timers":[{"id":2,"kind":"timer","label":null,"seconds":7200,"until":1800007200000},
                       {"id":1,"kind":"timer","label":"tea","seconds":600,"until":1800000581000}]}
            """#
        ).tiles[1]
        #expect(tile.eyebrow == "Timers · 2" && tile.value == "9:41", "the soonest")
        #expect(tile.detail.hasPrefix("tea · rings at "))
        let long = try content(
            #"{"timers":[{"id":2,"kind":"alarm","label":null,"until":1800006060000}]}"#)
        #expect(long.tiles[1].value == "1 h 41 min" && long.tiles[1].eyebrow == "Alarm")
    }

    /// As strata-agents writes them (spend/mod.rs, limits.rs).
    @Test func spendAndLimits() throws {
        let spend = #"""
            "spend":{"cacheReadTokens":610871,"cacheWriteTokens":174406,"costUsd":0.861045085,"estimate":true,
              "inputTokens":7724,"outputTokens":3192,"since":"2026-12-28","projects":[
              {"cacheReadTokens":1,"cacheWriteTokens":1,"costUsd":0.8551858,"inputTokens":1,"outputTokens":1,"project":2,"projectName":"strata"},
              {"cacheReadTokens":1,"cacheWriteTokens":1,"costUsd":0.005859285,"inputTokens":1,"outputTokens":1,"project":null,"projectName":null}]}
            """#
        let plain = try content(#"{\#(spend),"limits":{"limited":null,"windows":[]}}"#).tiles[1]
        #expect(plain.eyebrow == "Spend · week" && plain.value == "$0.86" && plain.unit == "est.")
        #expect(plain.shares.count == 2 && plain.meters.isEmpty)
        let limited = try content(
            #"""
            {\#(spend),"limits":{"limited":null,"windows":[
              {"type":"five_hour","status":"allowed_warning","utilization":0.86,"resetsAt":1800002880000,"seenAt":1,"stale":false},
              {"type":"seven_day","status":"allowed","utilization":null,"resetsAt":null,"seenAt":1,"stale":true},
              {"type":"overage","status":"rejected","utilization":1.0,"resetsAt":null,"seenAt":1,"stale":false}]}}
            """#
        ).tiles[1]
        #expect(limited.aside == "$1 est.")
        #expect(
            limited.meters == [
                .init(label: "5h", level: 0.86, text: "48m", tone: .warn),
                .init(label: "wk", level: 0, text: "reset", tone: .normal),
            ])
        #expect(try content("{}").tiles[1].detail == "no spend yet")
    }

    @Test func withoutTheDaemonItClaimsNothing() throws {
        var source = try source(
            #"""
            {"projects":[{"id":2,"name":"s","path":"/s","open":true,"active":true,"windows":2,"home":false,"color":0}],
             "agents":[{"id":"a","state":"failed"}],"awake":{"on":true,"until":null,"holders":[]},
             "timers":[{"id":1,"kind":"alarm","label":null,"until":1800006060000}]}
            """#)
        source.isConnected = false
        let content = OverlayContent(source, on: "A", battery: Battery(percent: 50), now: now)
        #expect(content.tabs.isEmpty && content.chips.isEmpty)
        #expect(content.tiles.map(\.value) == ["--", "--", "50%"])
        #expect(!content.clock.isEmpty && !content.date.isEmpty)
    }

    @Test func updatesCarryTheNewParts() throws {
        let line = #"""
            {"method":"state.update","params":{"seq":1,"part":"limits","value":{"limited":null,"windows":[]}}}
            """#
        #expect(try JSONDecoder().decode(Update.self, from: Data(line.utf8)).parts.limits?.windows == [])
        #expect(Parts.names.contains("spend") && Parts.names.contains("limits"))
    }

    @Test func fitsInItsShareOfTheMonitor() {
        let laptop = OverlayLayout(size: .init(width: 1440, height: 900))
        #expect(laptop.most == 540)
        #expect(laptop.shown(of: 10) == 10)
        #expect(laptop.shown(of: 11) == 9, "the last line counts the others")
        let wide = OverlayLayout(size: .init(width: 5120, height: 900))
        #expect(wide.shown(of: 11) == 9, "one on a line, however wide")
        #expect(OverlayLayout(size: .init(width: 600, height: 300)).shown(of: 5) == 0)
        #expect(laptop.height(for: 0) == laptop.height(for: 1))
        #expect(laptop.height(for: 2) == laptop.height(for: 1) + OverlayLayout.row)
        #expect(laptop.height(for: 99) == laptop.height(for: 10) && laptop.height(for: 99) <= laptop.most)
    }
}

@Suite struct BatteryTests {
    private func battery(_ changes: [String: Any]) -> Battery? {
        Battery(
            [
                kIOPSTypeKey: kIOPSInternalBatteryType, kIOPSIsPresentKey: true,
                kIOPSCurrentCapacityKey: 78, kIOPSMaxCapacityKey: 100, kIOPSIsChargingKey: false,
                kIOPSPowerSourceStateKey: kIOPSBatteryPowerValue, kIOPSTimeToEmptyKey: 310,
                kIOPSTimeToFullChargeKey: 0,
            ].merging(changes) { $1 })
    }

    @Test func readsWhatMacOSSays() {
        #expect(battery([:])?.detail == "5h 10m left")
        #expect(battery([kIOPSTimeToEmptyKey: -1])?.detail == "on battery")
        let charging: [String: Any] = [
            kIOPSIsChargingKey: true, kIOPSPowerSourceStateKey: kIOPSACPowerValue,
            kIOPSTimeToFullChargeKey: 25,
        ]
        #expect(battery(charging)?.detail == "full in 25 min")
        #expect(battery(charging.merging([kIOPSIsChargingKey: false]) { $1 })?.detail == "plugged in")
        #expect(battery(charging.merging([kIOPSIsChargedKey: true]) { $1 })?.detail == "full")
        #expect(battery([kIOPSTypeKey: kIOPSUPSType]) == nil)
        let low = battery([kIOPSCurrentCapacityKey: 19])
        #expect(low?.isLow == true && low?.isCritical == false)
    }

    @Test func aLowChargeIsReadableOnBlack() {
        var theme = Theme()
        theme.error = "d20f39"
        let battery = Battery(percent: 8)
        #expect(battery.textColor(theme.onBlack, normal: "") == "d20f39")
        theme.dark = false
        #expect(battery.textColor(theme.onBlack, normal: "") == Theme().error)
    }

    @Test func itsColoursAreLinuxs() {
        let theme = Theme()
        func colors(_ percent: Int, isPluggedIn: Bool = false) -> [String] {
            let battery = Battery(percent: percent, isPluggedIn: isPluggedIn)
            return [battery.lineColor(theme), battery.textColor(theme, normal: theme.text2)]
        }
        #expect(colors(20) == [theme.text3, theme.text2])
        #expect(colors(19) == [theme.warn, theme.warn])
        #expect(colors(9) == [theme.error, theme.error])
        #expect(colors(9, isPluggedIn: true) == [theme.ok, theme.text2])
    }
}

/// What Carbon sends for a press and a release.
@Suite struct HotkeyTests {
    private func send(_ kind: Int, _ hotkey: UInt32) {
        var event: EventRef?
        CreateEvent(nil, OSType(kEventClassKeyboard), UInt32(kind), 0, 0, &event)
        var id = EventHotKeyID(signature: 0x5354_5241, id: hotkey)
        SetEventParameter(
            event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
            MemoryLayout<EventHotKeyID>.size, &id)
        SendEventToEventTarget(event, GetApplicationEventTarget())
    }

    @Test func tellsAPressFromARelease() throws {
        var log: [String] = []
        let bind = Config.Bind(app: .overlay, key: "f20", mods: ["SUPER", "ALT", "CTRL", "SHIFT"])
        try #require(Hotkey(bind, released: { log.append("up") }, action: { log.append("down") }) != nil)
        send(kEventHotKeyPressed, 1)
        send(kEventHotKeyReleased, 1)
        send(kEventHotKeyReleased, 99)
        #expect(log == ["down", "up"])
    }
}

private final class FakeOverlayBackend: OverlayBackend {
    var calls: [String] = []
    var error: CallError?
    func open(project id: Int, on monitor: String) async throws { calls.append("open \(id)") }
    func show(project id: Int) async throws { calls.append("show \(id)") }
    func keepAwake(_ which: AwakeSwitch) async throws {
        calls.append(which.rawValue)
        if let error { throw error }
    }
}

/// With its real window, unseen. Not where there is no monitor.
@Suite(.serialized, .enabled(if: !NSScreen.screens.isEmpty)) struct OverlayTests {
    private let backend = FakeOverlayBackend()
    private let overlay: Overlay
    private final class Place { var index = 0 }
    private let screen = Place()
    private let keys = OverlayHold.Keys(key: true, modifiers: true)

    init() throws {
        let hold = OverlayHold(delay: 0, isButtonDown: { true })
        overlay = Overlay(
            backend: backend, theme: Theme(), hold: hold, place: { [screen] in NSScreen.screens[screen.index] },
            battery: { Battery(percent: 78) })
        overlay.panel.alphaValue = 0
        overlay.panel.shadowPanel.alphaValue = 0
        overlay.grace = 0
        overlay.update(connected: true)
        overlay.update(
            try parts(
                #"""
                {"projects":[
                  {"id":1,"name":"Home","path":"/","open":true,"active":false,"windows":0,"home":true},
                  {"id":2,"name":"strata","path":"/s","open":true,"active":true,"windows":2,"home":false,"color":0}],
                 "aerospace":{"monitors":[{"name":"A","focused":true,"project":2}]},
                 "awake":{"on":false,"until":null,"holders":[]},
                 "agents":[{"id":"a","projectId":2,"state":"running","title":"Tests","hosted":true}]}
                """#))
    }

    private func parts(_ json: String) throws -> Parts {
        try JSONDecoder().decode(Parts.self, from: Data(json.utf8))
    }

    private func press() { overlay.hold.press { [keys] in keys } }

    private func click(x: Double, fromTop y: Double) async throws {
        let window = overlay.panel
        // SwiftUI has laid it out by then. Whoever uses this Mac may change
        // apps meanwhile, which hides it.
        for _ in 0..<5 {
            try await Task.sleep(for: .milliseconds(400))
            if overlay.hold.isShown { break }
            press()
        }
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            window.sendEvent(
                try #require(
                    NSEvent.mouseEvent(
                        with: type, location: .init(x: x, y: window.frame.height - y),
                        modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                        clickCount: 1, pressure: 1)))
        }
        for _ in 0..<40 where overlay.hold.isShown && backend.calls.isEmpty {
            try await Task.sleep(for: .milliseconds(50))
        }
        // For the answer.
        try await Task.sleep(for: .milliseconds(100))
    }

    @Test func isAQuietWindow() async throws {
        let active = NSApp?.isActive ?? false
        press()
        #expect(overlay.panel.isVisible && !overlay.panel.isKeyWindow && !overlay.panel.canBecomeKey)
        #expect((NSApp?.isActive ?? false) == active)
        #expect(overlay.model.content.chips.count == 1)
        overlay.release()
        #expect(overlay.panel.ignoresMouseEvents, "clicks go through it while it leaves")
        for _ in 0..<100 where overlay.panel.isVisible { try await Task.sleep(for: .milliseconds(50)) }
        #expect(!overlay.panel.isVisible)
        // What changes meanwhile is not drawn.
        overlay.update(try parts(#"{"agents":[]}"#))
        #expect(overlay.model.content.chips.count == 1)
        press()
        #expect(overlay.model.content.chips.isEmpty)
        overlay.close()
    }

    /// It takes every click in its frame.
    @Test func isNoTallerThanTheShade() async throws {
        press()
        let view = try #require(overlay.panel.contentView)
        func drawn() throws -> Double {
            view.layoutSubtreeIfNeeded()
            let ideal = NSHostingView(
                rootView: OverlayView(
                    model: overlay.model, theme: Theme(), open: { _ in }, choose: { _ in },
                    toggleAwake: {}
                ).fixedSize(horizontal: false, vertical: true).frame(width: view.frame.width))
            return ideal.fittingSize.height
        }
        let top = overlay.panel.frame.maxY
        #expect(try overlay.panel.frame.height == drawn())
        let agents = (0..<7).map { #"{"id":"\#($0)","projectId":2,"state":"idle","hosted":true}"# }
        overlay.update(try parts("{\"agents\":[\(agents.joined(separator: ","))]}"))
        let height: Double = overlay.panel.frame.height
        #expect(height == overlay.model.layout.height(for: 7))
        #expect(try overlay.panel.frame.height == drawn())
        #expect(overlay.panel.frame.maxY == top)
        overlay.close()
    }

    @Test func itsShadowTakesNoClicks() async throws {
        let shadow = overlay.panel.shadowPanel
        func isBelowTheShade() -> Bool {
            let shade = overlay.panel.frame
            return shadow.frame.maxY == shade.maxY && shadow.frame.minY == shade.minY - 56
                && shadow.frame.minX == shade.minX && shadow.frame.width == shade.width
        }
        press()
        #expect(shadow.isVisible && shadow.ignoresMouseEvents && isBelowTheShade())
        #expect(shadow.level == overlay.panel.level)
        let height = shadow.frame.height
        let agents = (0..<7).map { #"{"id":"\#($0)","projectId":2,"state":"idle","hosted":true}"# }
        overlay.update(try parts("{\"agents\":[\(agents.joined(separator: ","))]}"))
        #expect(shadow.frame.height > height && isBelowTheShade())
        overlay.release()
        for _ in 0..<100 where overlay.panel.isVisible { try await Task.sleep(for: .milliseconds(50)) }
        #expect(!overlay.panel.isVisible && !shadow.isVisible)
    }

    /// What was done just before the press is told of after it.
    @Test func whatComesLateDoesNotCloseIt() throws {
        overlay.grace = 60
        press()
        overlay.update(try parts(#"{"aerospace":{"monitors":[{"name":"A","focused":true,"project":1}]}}"#))
        let workspace = NSWorkspace.shared.notificationCenter
        workspace.post(name: NSWorkspace.didActivateApplicationNotification, object: nil)
        #expect(overlay.hold.isShown && overlay.panel.isVisible)
        workspace.post(name: NSWorkspace.willSleepNotification, object: nil)
        #expect(!overlay.hold.isShown)
    }

    @Test func movesToTheMonitorThatGotTheFocus() throws {
        guard NSScreen.screens.count > 1 else { return }
        overlay.grace = 60
        press()
        screen.index = 1
        overlay.update(try parts(#"{"aerospace":{"monitors":[{"name":"A","focused":true,"project":1}]}}"#))
        #expect(overlay.hold.isShown && overlay.panel.frame.maxY == NSScreen.screens[1].frame.maxY)
        #expect(overlay.panel.frame.minX == NSScreen.screens[1].frame.minX)
        #expect(overlay.panel.shadowPanel.frame.maxY == NSScreen.screens[1].frame.maxY)
        #expect(overlay.panel.shadowPanel.frame.minX == NSScreen.screens[1].frame.minX)
        overlay.close()
    }

    @Test func anotherKeyClosesItUntilTheRelease() {
        press()
        overlay.close()
        press()
        #expect(!overlay.hold.isShown)
        overlay.release()
        press()
        #expect(overlay.hold.isShown)
        overlay.close()
    }

    @Test(arguments: [
        NSWorkspace.sessionDidResignActiveNotification, NSWorkspace.willSleepNotification,
        NSWorkspace.screensDidSleepNotification, NSWorkspace.activeSpaceDidChangeNotification,
        NSWorkspace.didActivateApplicationNotification,
    ])
    func hidesWhenTheReleaseMayNotCome(_ name: Notification.Name) {
        press()
        NSWorkspace.shared.notificationCenter.post(name: name, object: nil)
        #expect(!overlay.hold.isShown)
    }

    @Test func hidesWhenAMonitorGoes() {
        press()
        NotificationCenter.default.post(
            name: NSApplication.didChangeScreenParametersNotification, object: nil)
        #expect(!overlay.hold.isShown)
    }

    @Test func hidesWhenTheFocusMoves() throws {
        press()
        overlay.update(try parts(#"{"aerospace":{"monitors":[{"name":"A","focused":true,"project":2}]}}"#))
        #expect(overlay.hold.isShown, "nothing moved")
        overlay.update(try parts(#"{"aerospace":{"monitors":[{"name":"A","focused":true,"project":1}]}}"#))
        #expect(!overlay.hold.isShown)
    }

    @Test func aClickGoesToAProject() async throws {
        press()
        try await click(x: 60, fromTop: 20)
        #expect(backend.calls == ["open 2"])
        #expect(!overlay.hold.isShown)
        overlay.close()
    }

    @Test func aClickOpensASession() async throws {
        var opened: [String] = []
        overlay.onOpenSession = { opened.append("\($0) \($1)") }
        press()
        let layout = overlay.model.layout
        let row = layout.tabRow + OverlayLayout.space + OverlayLayout.header + 16
            + OverlayLayout.boxHeading + OverlayLayout.row / 2
        try await click(x: 120, fromTop: row)
        #expect(opened == ["2 a"] && backend.calls.isEmpty)
        #expect(!overlay.hold.isShown)
        overlay.close()
    }

    @Test func keepAwakeSaysWhyItFailed() async throws {
        backend.error = CallError(message: "macOS refused")
        press()
        let header = overlay.model.layout.tabRow + OverlayLayout.space
        try await click(x: 480, fromTop: header + 44)
        #expect(backend.calls == ["awake-on"])
        #expect(overlay.hold.isShown && overlay.model.content.tiles[0].detail == "macOS refused")
        overlay.close()
    }
}
