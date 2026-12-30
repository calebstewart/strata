import Foundation
import IOKit.ps

/// The Mac's own battery, as macOS tells of it. `nil` without one.
nonisolated struct Battery: Equatable, Sendable {
    var percent: Int
    var isCharging = false
    var isFull = false
    var isPluggedIn = false
    /// Until it is empty, or full while it charges. `nil` while macOS still
    /// works it out.
    var minutes: Int?

    static func read() -> Battery? {
        guard let info = IOPSCopyPowerSourcesInfo()?.takeRetainedValue(),
            let sources = IOPSCopyPowerSourcesList(info)?.takeRetainedValue() as? [CFTypeRef]
        else { return nil }
        return sources.lazy
            .compactMap {
                IOPSGetPowerSourceDescription(info, $0)?.takeUnretainedValue() as? [String: Any]
            }
            .compactMap(Battery.init).first
    }

    /// Calls `act` whenever macOS has something new to say of the battery, for
    /// as long as the app runs. Nothing is asked in between.
    @MainActor static func watch(_ act: @escaping @MainActor () -> Void) {
        final class Watch {
            let act: @MainActor () -> Void
            init(_ act: @escaping @MainActor () -> Void) { self.act = act }
        }
        let watch = Unmanaged.passRetained(Watch(act))
        let source = IOPSNotificationCreateRunLoopSource(
            { context in
                guard let context else { return }
                let watch = Unmanaged<Watch>.fromOpaque(context).takeUnretainedValue()
                // It is on the main run loop.
                MainActor.assumeIsolated { watch.act() }
            }, watch.toOpaque())
        guard let source = source?.takeRetainedValue() else { return watch.release() }
        CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
    }

    init(
        percent: Int, isCharging: Bool = false, isFull: Bool = false, isPluggedIn: Bool = false,
        minutes: Int? = nil
    ) {
        self.percent = percent
        self.isCharging = isCharging
        self.isFull = isFull
        self.isPluggedIn = isPluggedIn
        self.minutes = minutes
    }

    /// `nil` for another kind of source, as a UPS.
    init?(_ source: [String: Any]) {
        guard source[kIOPSTypeKey] as? String == kIOPSInternalBatteryType,
            source[kIOPSIsPresentKey] as? Bool != false,
            let charge = source[kIOPSCurrentCapacityKey] as? Int,
            let most = source[kIOPSMaxCapacityKey] as? Int, most > 0
        else { return nil }
        percent = Int((100 * Double(charge) / Double(most)).rounded())
        isCharging = source[kIOPSIsChargingKey] as? Bool ?? false
        isFull = source[kIOPSIsChargedKey] as? Bool ?? false
        isPluggedIn = source[kIOPSPowerSourceStateKey] as? String == kIOPSACPowerValue
        // -1 while it is not known.
        let left = source[isCharging ? kIOPSTimeToFullChargeKey : kIOPSTimeToEmptyKey] as? Int
        minutes = left.flatMap { $0 > 0 ? $0 : nil }
    }

    /// In the words of Linux's (shell/power.js).
    var detail: String {
        let time = minutes.map { $0 < 60 ? "\($0) min" : "\($0 / 60)h \($0 % 60)m" }
        if isFull { return "full" }
        if isCharging { return time.map { "full in \($0)" } ?? "charging" }
        if isPluggedIn { return "plugged in" }
        return time.map { "\($0) left" } ?? "on battery"
    }

    var isLow: Bool { !isPluggedIn && percent < 20 }
    var isCritical: Bool { !isPluggedIn && percent < 10 }

    /// 0 to 1.
    var level: Double { min(1, max(0, Double(percent) / 100)) }

    /// Of its words: `normal`, but for a low charge.
    func textColor(_ theme: Theme, normal: String) -> String {
        isCritical ? theme.error : isLow ? theme.warn : normal
    }

    /// Of its part of the status line (shell/Battery.qml).
    func lineColor(_ theme: Theme) -> String {
        isPluggedIn ? theme.ok : textColor(theme, normal: theme.text3)
    }
}
