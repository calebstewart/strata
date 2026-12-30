import AppKit
import Carbon.HIToolbox

/// A key that works whatever app is in front. Carbon's hotkeys are the only
/// ones that need no privacy permission.
public final class Hotkey {
    private static var actions: [UInt32: (pressed: () -> Void, released: () -> Void)] = [:]
    private static var installed = false

    /// `nil` when there is no such key, or another app holds it exclusively.
    @discardableResult
    public init?(
        _ bind: Config.Bind, released: @escaping () -> Void = {}, action: @escaping () -> Void
    ) {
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
        Self.actions[id] = (action, released)
    }

    private static func install() {
        guard !installed else { return }
        installed = true
        let kinds = [kEventHotKeyPressed, kEventHotKeyReleased].map {
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32($0))
        }
        InstallEventHandler(
            GetApplicationEventTarget(),
            { _, event, _ in
                var id = EventHotKeyID()
                GetEventParameter(
                    event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                    nil, MemoryLayout<EventHotKeyID>.size, nil, &id)
                let hotkey = id.id
                let isPress = GetEventKind(event) == UInt32(kEventHotKeyPressed)
                // Carbon calls this on the main thread.
                MainActor.assumeIsolated {
                    let actions = Hotkey.actions[hotkey]
                    if isPress { actions?.pressed() } else { actions?.released() }
                }
                return noErr
            }, kinds.count, kinds, nil, nil)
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
        "right": kVK_RightArrow, "home": kVK_Home, "end": kVK_End, "pageUp": kVK_PageUp,
        "pageDown": kVK_PageDown, "forwardDelete": kVK_ForwardDelete,
        "sectionSign": kVK_ISO_Section,
        "f1": kVK_F1, "f2": kVK_F2, "f3": kVK_F3, "f4": kVK_F4, "f5": kVK_F5, "f6": kVK_F6,
        "f7": kVK_F7, "f8": kVK_F8, "f9": kVK_F9, "f10": kVK_F10, "f11": kVK_F11,
        "f12": kVK_F12, "f13": kVK_F13, "f14": kVK_F14, "f15": kVK_F15, "f16": kVK_F16,
        "f17": kVK_F17, "f18": kVK_F18, "f19": kVK_F19, "f20": kVK_F20,
        "keypad0": kVK_ANSI_Keypad0, "keypad1": kVK_ANSI_Keypad1, "keypad2": kVK_ANSI_Keypad2,
        "keypad3": kVK_ANSI_Keypad3, "keypad4": kVK_ANSI_Keypad4, "keypad5": kVK_ANSI_Keypad5,
        "keypad6": kVK_ANSI_Keypad6, "keypad7": kVK_ANSI_Keypad7, "keypad8": kVK_ANSI_Keypad8,
        "keypad9": kVK_ANSI_Keypad9, "keypadClear": kVK_ANSI_KeypadClear,
        "keypadDecimalMark": kVK_ANSI_KeypadDecimal, "keypadDivide": kVK_ANSI_KeypadDivide,
        "keypadEnter": kVK_ANSI_KeypadEnter, "keypadEqual": kVK_ANSI_KeypadEquals,
        "keypadMinus": kVK_ANSI_KeypadMinus, "keypadMultiply": kVK_ANSI_KeypadMultiply,
        "keypadPlus": kVK_ANSI_KeypadPlus,
    ]
}
