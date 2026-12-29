import AppKit
import Carbon.HIToolbox

/// A key that works whatever app is in front. Carbon's hotkeys are the only
/// ones that need no privacy permission.
public final class Hotkey {
    private static var actions: [UInt32: () -> Void] = [:]
    private static var installed = false

    /// `nil` when there is no such key, or another app holds it exclusively.
    @discardableResult
    public init?(_ bind: Config.Bind, action: @escaping () -> Void) {
        guard let code = Self.code(of: bind.key), let modifiers = Self.modifiers(bind.mods) else {
            return nil
        }
        Self.install()
        let id = UInt32(Self.actions.count + 1)
        var hotkey: EventHotKeyRef?
        let status = RegisterEventHotKey(
            code, modifiers, EventHotKeyID(signature: 0x5354_5241, id: id),
            GetApplicationEventTarget(), 0, &hotkey)
        guard status == noErr else { return nil }
        Self.actions[id] = action
    }

    private static func install() {
        guard !installed else { return }
        installed = true
        var pressed = EventTypeSpec(
            eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        InstallEventHandler(
            GetApplicationEventTarget(),
            { _, event, _ in
                var id = EventHotKeyID()
                GetEventParameter(
                    event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                    nil, MemoryLayout<EventHotKeyID>.size, nil, &id)
                let pressed = id.id
                // Carbon calls this on the main thread.
                MainActor.assumeIsolated { Hotkey.actions[pressed]?() }
                return noErr
            }, 1, &pressed, nil, nil)
    }

    nonisolated static func modifiers(_ names: [String]) -> UInt32? {
        var flags = 0
        for name in names {
            switch name.uppercased() {
            case "SUPER": flags |= cmdKey
            case "ALT": flags |= optionKey
            case "CTRL": flags |= controlKey
            case "SHIFT": flags |= shiftKey
            default: return nil
            }
        }
        return UInt32(flags)
    }

    /// The key at this place on a US keyboard, as AeroSpace's names mean.
    nonisolated static func code(of name: String) -> UInt32? {
        let key = name.count == 1 ? name.lowercased() : name
        return codes[key].map(UInt32.init)
    }

    private nonisolated static let codes: [String: Int] = [
        "a": kVK_ANSI_A, "b": kVK_ANSI_B, "c": kVK_ANSI_C, "d": kVK_ANSI_D, "e": kVK_ANSI_E,
        "f": kVK_ANSI_F, "g": kVK_ANSI_G, "h": kVK_ANSI_H, "i": kVK_ANSI_I, "j": kVK_ANSI_J,
        "k": kVK_ANSI_K, "l": kVK_ANSI_L, "m": kVK_ANSI_M, "n": kVK_ANSI_N, "o": kVK_ANSI_O,
        "p": kVK_ANSI_P, "q": kVK_ANSI_Q, "r": kVK_ANSI_R, "s": kVK_ANSI_S, "t": kVK_ANSI_T,
        "u": kVK_ANSI_U, "v": kVK_ANSI_V, "w": kVK_ANSI_W, "x": kVK_ANSI_X, "y": kVK_ANSI_Y,
        "z": kVK_ANSI_Z,
        "0": kVK_ANSI_0, "1": kVK_ANSI_1, "2": kVK_ANSI_2, "3": kVK_ANSI_3, "4": kVK_ANSI_4,
        "5": kVK_ANSI_5, "6": kVK_ANSI_6, "7": kVK_ANSI_7, "8": kVK_ANSI_8, "9": kVK_ANSI_9,
        "minus": kVK_ANSI_Minus, "equal": kVK_ANSI_Equal, "period": kVK_ANSI_Period,
        "comma": kVK_ANSI_Comma, "slash": kVK_ANSI_Slash, "backslash": kVK_ANSI_Backslash,
        "quote": kVK_ANSI_Quote, "semicolon": kVK_ANSI_Semicolon, "backtick": kVK_ANSI_Grave,
        "leftSquareBracket": kVK_ANSI_LeftBracket, "rightSquareBracket": kVK_ANSI_RightBracket,
        "space": kVK_Space, "enter": kVK_Return, "esc": kVK_Escape, "backspace": kVK_Delete,
        "tab": kVK_Tab, "left": kVK_LeftArrow, "down": kVK_DownArrow, "up": kVK_UpArrow,
        "right": kVK_RightArrow,
    ]
}
