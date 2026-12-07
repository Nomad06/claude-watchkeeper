import AppKit

public extension PanelKey {
    /// Maps a key press in the panel to a `PanelKey`. While a text field has focus (logbook
    /// search), only esc and the ⌘ shortcuts are taken; every other key types. While a button
    /// has keyboard focus (`controlFocused`), Space and Return are left to press it.
    static func from(
        keyCode: UInt16,
        modifiers: NSEvent.ModifierFlags,
        characters: String?,
        typing: Bool,
        controlFocused: Bool = false
    ) -> PanelKey? {
        let mods = modifiers.intersection([.command, .option, .control, .shift])
        if mods == .command {
            switch characters?.lowercased() {
            case "1": return .sessionsTab
            case "2": return .logbookTab
            case "f": return .search
            case ",": return .settings
            default: return nil
            }
        }
        if keyCode == 53 { return .escape }
        guard !typing, mods.isEmpty else { return nil }
        if controlFocused && [36, 76, 49].contains(keyCode) { return nil }
        switch keyCode {
        case 126: return .up
        case 125: return .down
        case 123: return .left
        case 124: return .right
        case 36, 76: return .enter
        case 49: return .space
        default: return nil
        }
    }
}

/// Which panel controls have keyboard focus (Tab, with Full Keyboard Access). The buttons report
/// to `shared` through `reportsFocus()`; the panel reads `any` and resets it on open and close.
@MainActor
public final class ControlFocus {
    public static let shared = ControlFocus()
    private var focused: Set<UUID> = []

    public init() {}

    public var any: Bool { !focused.isEmpty }

    public func set(_ id: UUID, focused on: Bool) {
        if on {
            focused.insert(id)
        } else {
            focused.remove(id)
        }
    }

    public func reset() {
        focused.removeAll()
    }
}
